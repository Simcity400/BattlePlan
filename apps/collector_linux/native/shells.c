#include "linux.h"

struct Rules;
static u32 tries(const struct Rules *rules, void *function, void *of);
static u32 tells_escape(void *of, const char *what);
static int gives_up(u32 hook);
static void writes_down(const struct Rules *rules, Call *call);
#define core_try(function, of, what) tries(rules, (void *)(function), of)
#define core_give_family_up(hook) gives_up(hook)
#define core_answer(function, of, what) tells_escape(of, what)
#define core_note(call) writes_down(rules, call)
#include "../../collector/native/shells.c"
#undef core_try
#undef core_give_family_up
#undef core_answer
#undef core_note

static int begins_to_ask(Thread *t) {
    atomic_store_explicit(asks_of(t), 1, memory_order_relaxed);
    atomic_signal_fence(memory_order_seq_cst);
    return atomic_load_explicit(&core_watching, memory_order_acquire) != 0;
}
static void has_asked(Thread *t) { atomic_store_explicit(asks_of(t), 0, memory_order_release); }
static __declspec(thread) u32 is_kept_out;
static u32 tries(const Rules *rules, void *function, void *of) {
    Thread *t = core_own;
    u32 answer = 0;
    is_kept_out = 1;
    if (!t) return 0;
    if (begins_to_ask(t) && !core_family_refused(rules->family)) { is_kept_out = 0; answer = core_try(function, of, rules->name); }
    has_asked(t);
    return answer;
}
static int gives_up(u32 hook) { return !is_kept_out && core_give_family_up(hook); }
static u32 tells_escape(void *of, const char *what) {
    if (!core_own) return 0;
    begins_to_ask(core_own);
    u32 answer = core_answer(core_escaped, of, what);
    has_asked(core_own);
    return answer;
}
static void writes_down(const Rules *rules, Call *call) {
    if (begins_to_ask(call->thread) && !core_family_refused(rules->family)) core_note(call);
    has_asked(call->thread);
}
void core_answers_end(void) {
    FlushProcessWriteBuffers();
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) while (atomic_load(asks_of(t))) Sleep(1);
}

typedef struct Asked { u32 line, hook; const Registers *registers; Given *given; u64 *result; } Asked;
static u32 arrive(void *of) { Asked *a = of; return core_native_arrive(a->line, a->hook, a->registers, a->given); }
static u32 finish(void *of) { Asked *a = of; return core_native_finish(a->line, a->hook, a->registers, a->result); }
static u32 is_here(u32 line, u32 hook, const Registers *registers, Given *given) {
    Asked asked = {line, hook, registers, given, NULL};
    u32 answer = ask_callback(arrive, &asked, all[hook], hook);
    if (answer == IS_UNREAD) core_stop(FAILED, all[hook]->name, "a value that the native game should have there can't be read");
    return answer;
}

__declspec(thread) u64 core_native_seen[7];
static __declspec(noinline) void sees(const Call *call) {
    static const uint8_t kept[] = {RBX, RBP, R12, R13, R14, R15}, given_in[] = {RDI, RSI, RDX, RCX, R8, R9};
    Registers registers = {.stack = call->stack, .caller = call->caller};
    Given given;
    for (u32 i = 0; i < ARRAYSIZE(kept); i++) registers.words[kept[i]] = core_native_seen[i];
    for (u32 i = 0; i < ARRAYSIZE(given_in) && i < all[call->hook]->count; i++) registers.words[given_in[i]] = call->arguments[i];
    registers.kept_at = (u64)&registers;
    if (!atomic_load(&core_watching) || is_here(seeing_lines[call->hook], call->hook, &registers, &given) != IS_HERE) return;
    memcpy(core_seen, given.registers, sizeof given.registers);
    core_seen[ARRAYSIZE(given.registers)] = given.stack;
}
static __declspec(noinline) void arrange(Call *call, u64 *answer, u32 order) {
    u64 *a = call->arguments;
    if (order == RESULT_FIRST) { u64 first = a[0]; a[0] = a[1]; a[1] = first; }
    if (order == RESULT_IN_RAX) {
        for (u32 i = all[call->hook]->count - 1; i > 1; i--) a[i] = a[i - 1];
        a[1] = (u64)answer;
    }
    if (order == SEES) sees(call);
}

typedef struct Line { u64 caller; u32 hook; uint8_t is_known, is_end, of_function; } Line;
static Line *lines;
static u32 line_count;
u32 core_native_lines(u32 count) {
    lines = core_zeroed((count + 1) * sizeof *lines);
    line_count = lines ? count : 0;
    return lines != NULL;
}
void core_native_line(u32 number, u32 hook, u64 caller, u32 is_end) {
    if (number < line_count) lines[number] = (Line){caller, hook, 1, is_end != 0, !caller};
}
void core_native_bind(u32 hook, u64 original) { *all[hook]->original = (void *)original; }
void core_native_shell(u32 hook, u32 order, u32 line) { orders[hook] = (uint8_t)order; seeing_lines[hook] = line; }
u32 core_native_takes(u32 hook) { return all[hook]->noted ? core_note_rule(hook)->takes : 0; }
void core_native_take(u32 hook, u32 which, i64 offset) {
    NoteRule *rule = &note_rules[hook];
    if (which < rule->takes) rule->take[which].offset = (int32_t)offset;
}

enum { PUSHED = 128 };
typedef struct Open { struct Open *next; u64 stack; u32 session, of_function; Call call; } Open;
static u32 session;
static Open *newest(Thread *t) { return *opens_of(t); }
static void put_away(Thread *t, Open *open) { open->next = *spares_of(t); *spares_of(t) = open; }
static void take_off(Thread *t, u64 stack) {
    for (Open *open; (open = newest(t)) && open->stack + PUSHED < stack;) {
        *opens_of(t) = open->next;
        if (open->call.has_event && open->session == session) core_event(&open->call.event);
        put_away(t, open);
    }
}
static Open *add_open(Thread *t) {
    Open *open = *spares_of(t);
    if (open) *spares_of(t) = open->next; else open = core_zeroed(sizeof *open);
    if (!open) { core_stop(NO_MEMORY, "a hooked call", "no memory to keep it until it is over"); return NULL; }
    open->next = newest(t);
    *opens_of(t) = open;
    return open;
}
static Open *open_of(Thread *t, u32 hook, u64 stack) {
    for (Open **at = opens_of(t), *open; (open = *at); at = &open->next) {
        if (open->call.hook != hook) continue;
        if (open->stack > stack + PUSHED && !open->of_function) return NULL;
        *at = open->next;
        return open;
    }
    return NULL;
}
void core_opens_end(Thread *t) {
    take_off(t, UINT64_MAX);
    for (Open *open; (open = *spares_of(t));) { *spares_of(t) = open->next; core_free(open); }
}

static void comes_by(const Line *line, u32 number, const Rules *rules, const Registers *registers) {
    Notice n;
    Given given;
    Call *call = &n.call;
    count_in(call, rules->family);
    call->hook = line->hook;
    call->caller = registers->caller;
    call->stack = registers->stack;
    begin(call);
    // A place that only looks and leaves a note does so as a writer, or the reader could empty the list under it.
    const NoteRule *leaves = rules->noted && rules->duty == LOOKS ? core_note_rule(line->hook) : NULL;
    int waits = rules->duty & (WRITES | INSIDE) || leaves;
    if (waits) writer_enters(call->thread, call->depth, leaves ? WRITES : rules->duty, rules->family); else looker_enters(call->thread);
    time_ours(call);
    if (rules->duty == INSIDE && call->depth == 0 && core_batches_seen() && atomic_load(&core_watching)) core_stop(FAILED, rules->name, "the game came here outside of every hooked writer");
    take_off(call->thread, registers->stack);
    u32 here = is_here(number, line->hook, registers, &given);
    call->watched = here == IS_HERE;
    if (rules->duty == VOIDS && here != IS_FOR_ANOTHER) core_world_void();
    if (here == IS_HERE) {
        memcpy(call->arguments, given.arguments, sizeof given.arguments);
        memcpy(n.registers, given.registers, sizeof given.registers);
        call->stack = n.stack = given.stack;
        for (u32 i = 0; leaves && i < leaves->count; i++) call->arguments[i] = given.registers[leaves->from[i]];
        if (rules->noted) writes_down(rules, call);
        else if (rules->before && !ask_callback(rules->before, call, rules, call->hook)) { call->row = EVERY_ROW; call->has_event = 0; }
    }
    if (rules->marks != MARKS_NO_MARKS && here != IS_FOR_ANOTHER && !(rules->noted && call->watched)) core_mark(rules->marks, call->row);
    Open *open = here == IS_HERE && rules->after ? add_open(call->thread) : NULL;
    if (call->has_event && !open) core_event(&call->event);
    if (waits) writer_leaves(call->thread, call->depth);
    count_out(call, rules->family);
    if (!open) return;
    open->stack = registers->stack;
    open->of_function = line->of_function;
    open->session = session;
    open->call = *call;
    open->call.timed = 0;
}
static void is_over(const Line *line, u32 number, const Rules *rules, const Registers *registers) {
    Thread *t = core_own;
    if (!t) return;
    take_off(t, registers->stack);
    Open *open = open_of(t, line->hook, registers->stack);
    if (!open) return;
    Call *call = &open->call;
    if (open->session == session) {
        Asked asked = {number, line->hook, registers, NULL, &call->result};
        call->depth = atomic_load_explicit(&t->inside, memory_order_relaxed);
        if (rules->duty & WRITES) writer_enters(t, call->depth, rules->duty, rules->family);
        if (ask_callback(finish, &asked, rules, line->hook) == IS_UNREAD) core_stop(FAILED, rules->name, "what the native game gives back can't be read");
        after(call, rules);
    }
    put_away(t, open);
}

void core_native_watched(Registers *registers, u64 number) {
    int before_us = errno;
    const Line *line = &lines[(u32)number];
    if (!atomic_load_explicit(&core_watching, memory_order_acquire) || number >= line_count || !line->is_known) return;
    if (core_family_refused(all[line->hook]->family)) return;
    registers->caller = line->of_function ? *(const u64 *)registers->stack : line->caller;
    if (line->is_end) is_over(line, (u32)number, rules_of(line->hook), registers);
    else comes_by(line, (u32)number, rules_of(line->hook), registers);
    errno = before_us;
}
extern void core_native_watch(void), core_native_over_call(void);
void core_native_frames(Frames *out) { *out = (Frames){(u64)core_native_watch, (u64)core_native_over_call}; }

void core_shells_anew(void) {
    session++;
    for (u32 family = 0; family < FAMILIES; family++) atomic_store(&refused[family], 0);
    atomic_store(&refusals, 0);
}
