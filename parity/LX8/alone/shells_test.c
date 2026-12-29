#include "alone.h"
#include "../../../pkg/collector/native/crew.h"
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>

extern u64 game_throws(u64, u64, u64), game_middle(u64, u64), game_middle_leaves(u64, u64), game_calls_over(u64), game_sees(u64);
extern void game_end_alone(void);
extern int game_catches(u64 (*function)(u64, u64, u64), u64, u64, u64);
extern u64 game_called_at, game_stack;
typedef struct State { u64 words[16]; uint8_t vectors[16][64]; u64 below[16], moved, xinuse; } State;
extern void walk_through(const State *before, State *after, u32 wide, u32 has_xgetbv1);

static u64 game_adds(u64 a, u64 b, u64 c) { return a + 10 * b + 100 * c; }
static u64 game_adds_two(u64 a, u64 b) { return a + b; }
static u64 game_same(u64 a) { return a; }
u64 middle_works(u64 a, u64 b) { return a ? game_middle(a - 1, b) + 1 : b; }

void hooks_begin(void) {
    heard = (Heard){.answers = IS_HERE};
    core_native_bind(HOOK_both, (u64)game_adds);
    core_native_bind(HOOK_turned, (u64)game_adds);
    core_native_bind(HOOK_short_answer, (u64)game_adds);
    core_native_bind(HOOK_sees, (u64)game_same);
    core_native_bind(HOOK_noted, (u64)game_adds_two);
    core_native_bind(HOOK_passes, (u64)game_same);
    core_native_bind(HOOK_another, (u64)game_same);
    core_native_bind(HOOK_batch, (u64)game_same);
    core_native_bind(HOOK_hourly, (u64)game_adds_two);
    core_native_lines(LINES);
    core_native_line(LINE_WALK, HOOK_sees, 0x4005, 0);
    core_native_line(LINE_AT, HOOK_middle, 0x5005, 0);
    core_native_line(LINE_END, HOOK_middle, 0x5010, 1);
    core_native_line(LINE_OVER, HOOK_sees, 0x4010, 0);
    core_native_line(LINE_SEES, HOOK_sees, 0x4020, 0);
    core_native_shell(HOOK_turned, RESULT_FIRST, LINE_SEES);
    core_native_shell(HOOK_short_answer, RESULT_IN_RAX, LINE_SEES);
    core_native_shell(HOOK_sees, SEES, LINE_SEES);
    if (core_native_takes(HOOK_noted) == 1) core_native_take(HOOK_noted, 0, 16);
}

static u64 marks[1];
static void anew(void) {
    core_close();
    core_answers_end();
    core_notes_anew();
    core_ledger_anew();
    core_marks_anew();
    core_gate_anew();
    core_shells_anew();
    core_marks_open(MARKS_armies, ARMIES);
    core_marks_take(MARKS_armies, marks, 1);
    heard = (Heard){.answers = IS_HERE};
    core_watch(offsetof(World, hour));
}
static Event events[64];
static u64 told(void) { core_events_number(); return core_events_take(events, ARRAYSIZE(events)); }

extern u32 core_idle(u32 hook, u32 argument, i64 offset, u32 what);
static int idle_tests(void) {
    enum { WHILE_AS_LONG = 1, WHILE_NO_INT = 3, WHILE_NO_LOCAL = 4 };
    static u32 managed[] = {7, 0};
    int ok = 1;
    anew();
    enter_passes((u64)managed);
    ok &= says(heard.before == 1 && told() == 1, "a hook that is asked before the call alone is asked");
    ok &= says(!core_idle(HOOK_passes, 0, 4, WHILE_AS_LONG) && !core_idle(HOOK_passes, 0, 4, WHILE_NO_LOCAL) && !core_idle(HOOK_passes, 1, 4, WHILE_NO_INT) && !core_idle(HOOK_both, 0, 4, WHILE_NO_INT) && !core_idle(HOOK_noted, 0, 4, WHILE_NO_INT), "a rule that needs the way back, an argument that isn't there, a hook with marks or with notes: none of them is taken");
    ok &= says(core_idle(HOOK_passes, 0, 4, WHILE_NO_INT) == 1, "a count is");
    anew();
    ok &= says(enter_passes((u64)managed) == (u64)managed && !heard.before && !told() && core_own->passed[FAMILY_orders].entered == core_own->passed[FAMILY_orders].left && !core_own->inside, "while the count is 0 nobody is asked, and the function goes its way");
    managed[1] = 2;
    enter_passes((u64)managed);
    ok &= says(heard.before == 1 && told() == 1, "with something to count he is");
    enter_passes(8);
    ok &= says(heard.before == 2, "and where nothing can be read as well");
    return ok;
}
static int function_tests(void) {
    int ok = 1;
    anew();
    ok &= says(enter_both(1, 2, 3) == 321 && heard.before == 1 && heard.after == 1 && heard.arguments[0] == 1 && heard.arguments[1] == 2 && heard.arguments[2] == 3 && heard.result == 321, "a function that is entered: its arguments, its answer");
    ok &= says(told() == 1 && events[0].hook == HOOK_both && events[0].fields[0] == 1 && events[0].fields[1] == 321, "its event is told once");
    ok &= says(core_marks_take(MARKS_armies, marks, 1) == 1 && marks[0] == 2, "its row is marked, and no other");
    ok &= says(!core_own->inside && core_own->passed[FAMILY_orders].entered == core_own->passed[FAMILY_orders].left, "nobody is inside any more");
    ok &= says(enter_turned(7, 8, 9) == 7 + 80 + 900 && heard.arguments[0] == 8 && heard.arguments[1] == 7 && heard.arguments[2] == 9, "an answer's place comes first in the native game and second on Windows");
    ok &= says(enter_short_answer(4, 5, 0) == 54 && heard.arguments[0] == 4 && heard.arguments[2] == 5 && heard.result == 54, "an answer that comes in a register lies at a place for the callback");
    ok &= says(game_sees(6) == 6 && heard.registers[RDI] == 6 && heard.registers[RBX] == 0x1234, "a callback sees the registers of whoever called");

    anew();
    atomic_store(&core_world_waits, 0);
    enter_another(1);
    ok &= says(!core_marks_take(MARKS_armies, marks, 1) && core_world_unread(), "a world that goes voids every mark, and the new one is unread");

    anew();
    core_family_refuse(FAMILY_orders);
    ok &= says(enter_both(1, 1, 1) == 111 && game_middle(0, 4) == 4 && !heard.before && !heard.arrived && !told(), "a family that isn't wanted is asked nothing");
    anew();
    ok &= says(enter_both(1, 1, 1) == 111 && heard.before == 1, "and is asked again in the next recording");
    return ok;
}

static _Atomic(u32) thrower_done, thrower_exit, pauser_in, pauser_exit;
static void *thread_that_throws(void *unused) {
    (void)unused;
    game_catches(enter_both, 1, 2, 3);
    atomic_store(&thrower_done, 1);
    while (!atomic_load(&thrower_exit)) Sleep(1);
    return NULL;
}
static u64 game_pauses(u64 a, u64 b, u64 c) {
    (void)a; (void)b; (void)c;
    atomic_store(&pauser_in, 1);
    while (!atomic_load(&pauser_exit)) Sleep(1);
    return 0;
}
static void *thread_that_pauses(void *unused) {
    (void)unused;
    enter_both(1, 2, 3);
    return NULL;
}

// Hold a new thread after it acquired a record, before it counted its first call.
// Let it enter on the first wait for old calls and return on the second.
static _Thread_local int arriving_here, waiting_here;
static _Atomic(u32) adopted, may_enter;
extern int __real_pthread_setspecific(pthread_key_t key, const void *value);
int __wrap_pthread_setspecific(pthread_key_t key, const void *value) {
    if (arriving_here) {
        atomic_store(&adopted, 1);
        while (!atomic_load(&may_enter)) Sleep(1);
        arriving_here = 0;
    }
    return __real_pthread_setspecific(key, value);
}
extern void __real_Sleep(DWORD milliseconds);
void __wrap_Sleep(DWORD milliseconds) {
    if (waiting_here == 1) {
        atomic_store(&may_enter, 1);
        while (!atomic_load(&pauser_in)) __real_Sleep(1);
        waiting_here = 2;
    } else if (waiting_here == 2) {
        atomic_store(&pauser_exit, 1);
        waiting_here = 3;
    }
    __real_Sleep(milliseconds);
}
static void *first_call(void *unused) {
    arriving_here = 1;
    return thread_that_pauses(unused);
}
static int first_call_at_detach(void) {
    pthread_t worker;
    anew();
    atomic_store(&pauser_in, 0);
    atomic_store(&pauser_exit, 0);
    core_native_bind(HOOK_both, (u64)game_pauses);
    if (pthread_create(&worker, NULL, first_call, NULL)) return says(0, "a new game thread");
    while (!atomic_load(&adopted)) Sleep(1);
    core_close();
    core_answers_end();
    waiting_here = 1;
    int waited = core_calls_end(5000) && waiting_here == 3;
    waiting_here = 0;
    atomic_store(&may_enter, 1);
    atomic_store(&pauser_exit, 1);
    pthread_join(worker, NULL);
    core_native_bind(HOOK_both, (u64)game_adds);
    anew();
    return says(waited && enter_both(1, 2, 3) == 321 && heard.before == 1 && heard.after == 1,
                "the second recording waits through the first call of a thread arriving at detach");
}
static void *thread_that_reuses(void *unused) {
    (void)unused;
    enter_both(2, 3, 4);
    return NULL;
}

static int escape_tests(void) {
    int ok = 1;
    anew();
    core_native_bind(HOOK_both, (u64)game_throws);
    ok &= says(game_catches(enter_both, 1, 2, 3) == 1, "an exception of the game passes through us to whoever catches it");
    ok &= says(heard.escaped == 1 && !heard.after && atomic_load(&core_stopped) == ESCAPED && !atomic_load(&core_watching), "it is told once, and ends the recording");
    ok &= says(!core_own->inside && core_own->passed[FAMILY_orders].escaped == 1, "whoever threw isn't inside any more");
    core_native_bind(HOOK_both, (u64)game_adds);
    game_called_at = (u64)game_throws;
    anew();
    ok &= says(game_catches((u64(*)(u64, u64, u64))game_calls_over, 1, 0, 0) == 1 && !heard.arrived, "an exception passes the frame that makes a call for the game, and the place behind it wasn't reached");
    game_called_at = (u64)game_same;
    ok &= says(game_calls_over(9) == 9 && heard.arrived == 1 && heard.arguments[0] == 9 && heard.last[RAX] == 9, "behind a call its answer is there");

    anew();
    heard.traps_in = IN_BEFORE;
    ok &= says(enter_both(1, 2, 3) == 321 && !atomic_load(&core_stopped) && core_family_refused(FAMILY_orders) && !heard.after, "a trap in front of the function costs its family, and neither the recording nor the game");
    ok &= says(enter_both(2, 2, 3) == 322 && !heard.before, "and nobody is asked behind it");
    anew();
    heard.traps_in = IN_AFTER;
    ok &= says(enter_both(1, 2, 3) == 321 && !atomic_load(&core_stopped) && core_family_refused(FAMILY_orders) && !told(), "a trap behind the function tells no event");
    anew();
    heard.traps_in = IN_LINES + LINE_AT;
    ok &= says(game_middle(0, 5) == 5 && !atomic_load(&core_stopped) && core_family_refused(FAMILY_orders) && !core_own->inside, "a trap in the middle of a function: the same");
    anew();
    heard.answers = IS_UNREAD;
    ok &= says(game_middle(0, 5) == 5 && atomic_load(&core_stopped) == FAILED, "a value that can't be read ends the recording");
    anew();
    heard.dies_in = IN_BEFORE;
    ok &= says(enter_both(1, 2, 3) == 321 && atomic_load(&core_gone) && atomic_load(&core_stopped) == TRAPPED && !atomic_load(asks_of(core_own)), "a trap that nobody can catch: the thread comes back from it, and no other goes in");
    atomic_store(&core_gone, 0);

    anew();
    core_threads_anew();
    atomic_store(&thrower_done, 0);
    atomic_store(&thrower_exit, 0);
    core_native_bind(HOOK_both, (u64)game_throws);
    pthread_t thrower, pauser, reuser;
    pthread_create(&thrower, NULL, thread_that_throws, NULL);
    while (!atomic_load(&thrower_done)) Sleep(1);
    anew();
    core_threads_anew();
    atomic_store(&thrower_exit, 1);
    pthread_join(thrower, NULL);
    Traffic traffic;
    atomic_store(&pauser_in, 0);
    atomic_store(&pauser_exit, 0);
    core_native_bind(HOOK_both, (u64)game_pauses);
    pthread_create(&pauser, NULL, thread_that_pauses, NULL);
    while (!atomic_load(&pauser_in)) Sleep(1);
    core_traffic(FAMILY_orders, &traffic);
    ok &= says(traffic.inside == 1 && traffic.escaped == 0, "a call under way is counted after an earlier escaping thread ended");
    atomic_store(&pauser_exit, 1);
    pthread_join(pauser, NULL);
    core_native_bind(HOOK_both, (u64)game_throws);
    game_catches(enter_both, 1, 2, 3);
    core_traffic(FAMILY_orders, &traffic);
    ok &= says(traffic.escaped == 1 && traffic.inside == 1, "a new exception is counted after an earlier escaping thread ended");
    core_native_bind(HOOK_both, (u64)game_adds);
    pthread_create(&reuser, NULL, thread_that_reuses, NULL);
    pthread_join(reuser, NULL);
    core_traffic(FAMILY_orders, &traffic);
    ok &= says(traffic.entered == 3 && traffic.escaped == 1 && traffic.inside == 1, "reusing that thread's record keeps the counts");
    return ok;
}

static __attribute__((noinline)) u64 far_below(u64 a, u64 b) {
    uint8_t room[4096];
    __asm__ volatile("" :: "r"(room) : "memory");
    u64 answer = game_middle_leaves(a, b);
    __asm__ volatile("" :: "r"(room) : "memory");
    return answer;
}
static int pairs_fit(u64 count, u64 b) {
    for (u64 i = 0; i < count; i++) if (events[i].fields[1] != b + events[i].fields[0]) return 0;
    return 1;
}
static int place_tests(void) {
    int ok = 1;
    anew();
    ok &= says(game_middle(1, 20) == 21 && heard.before == 2 && heard.after == 2 && heard.finished == 2 && heard.caller == 0x5005, "a place in the middle and the end of its function, one inside the other");
    ok &= says(told() == 2 && pairs_fit(2, 20) && events[0].fields[0] != events[1].fields[0], "each end finds its own beginning");
    anew();
    ok &= says(game_middle(5, 7) == 12 && told() == 6 && pairs_fit(6, 7), "six of them inside each other");
    anew();
    game_end_alone();
    ok &= says(!heard.after && !told(), "an end without a beginning says nothing");
    far_below(0, 3);
    ok &= says(!heard.after && !told(), "a beginning waits for its end");
    ok &= says(game_middle(0, 8) == 8 && heard.after == 1 && told() == 2 && events[0].fields[1] == 0 && events[1].fields[1] == 8, "and is told without one when the game comes by from further up");
    far_below(0, 3);
    anew();
    ok &= says(game_middle(0, 8) == 8 && told() == 1, "what a recording left open is nothing to the next one");
    ok &= says(core_marks_take(MARKS_armies, marks, 1) == 1 && marks[0] == 1, "a place marks its row");
    anew();
    heard.answers = IS_FOR_ANOTHER;
    ok &= says(game_middle(1, 8) == 9 && heard.arrived == 2 && !heard.before && !heard.after && core_marks_take(MARKS_armies, marks, 1) == 1 && !marks[0], "a visit that is another's is nobody's");
    return ok;
}

static u64 rss_kb(void) {
    FILE *file = fopen("/proc/self/status", "r");
    if (!file) return 0;
    char line[256];
    u64 kb = 0;
    while (fgets(line, sizeof line, file))
        if (!strncmp(line, "VmRSS:", 6)) { kb = strtoull(line + 6, NULL, 10); break; }
    fclose(file);
    return kb;
}

static int note_tests(void) {
    u64 words[] = {1, 2, 77};
    int ok = 1;
    anew();
    ok &= says(core_native_takes(HOOK_noted) == 1 && enter_noted(3, (u64)words) == 3 + (u64)words && !heard.noted, "a note is written and nothing is asked");
    words[2] = 5;
    ok &= says(core_notes_play() && heard.noted == 1 && heard.arguments[0] == 3 && heard.taken == 77, "it holds the word as it was, from where the native game has it");
    ok &= says(core_marks_take(MARKS_armies, marks, 1) == 1 && marks[0] == 8, "and marks its row when it is played");
    for (u64 i = 0; i < 5000; i++) enter_noted(i, (u64)words);
    heard.noted = 0;
    ok &= says(core_notes_play() && heard.noted == 5000, "5,000 notes fill several pieces of memory");
    enter_noted(1, (u64)words);
    anew();
    ok &= says(core_notes_play() && !heard.noted, "a note of the last recording isn't played in the next");

    u64 before_kb = rss_kb();
    for (u64 i = 0; i < 220000; i++) enter_noted(i, (u64)words);
    heard.noted = 0;
    int played = core_notes_play() && heard.noted == 220000;
    u64 peak_kb = rss_kb();
    anew();
    u64 after_kb = rss_kb();
    ok &= says(played && peak_kb > before_kb + 7000 && after_kb < before_kb + 1024, "spare note pieces are given back when a recording ends");
    enter_noted(9, (u64)words);
    heard.noted = 0;
    ok &= says(core_notes_play() && heard.noted == 1 && heard.arguments[0] == 9, "notes still work in the next recording after pieces are given back");
    return ok;
}

static void cpu_vector_caps(u32 *avx512, u32 *xgetbv1) {
    int words[4];
    u32 low = 0, high = 0;
    *avx512 = *xgetbv1 = 0;
    __cpuid(words, 0);
    int max_leaf = words[0];
    __cpuid(words, 1);
    if ((words[2] & ((1 << 27) | (1 << 28))) != ((1 << 27) | (1 << 28))) return;
    __asm__ volatile("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    if ((low & 6) != 6) return;
    if (max_leaf >= 7) {
        __asm__ volatile("cpuid" : "=a"(words[0]), "=b"(words[1]), "=c"(words[2]), "=d"(words[3]) : "a"(7), "c"(0));
        if ((words[1] & (1 << 16)) && (low & 0x46) == 0x46) *avx512 = 1;
    }
    if (max_leaf >= 0x0d) {
        __asm__ volatile("cpuid" : "=a"(words[0]), "=b"(words[1]), "=c"(words[2]), "=d"(words[3]) : "a"(0x0d), "c"(1));
        if (words[0] & 4) *xgetbv1 = 1;
    }
}
static void *comes_in(void *unused) { (void)unused; enter_both(1, 2, 3); return NULL; }
static void *lets_him_go(void *unused) { (void)unused; Sleep(60); atomic_store(&holds, 0); return NULL; }
static int end_tests(void) {
    pthread_t inside, later;
    anew();
    atomic_store(&is_held, 0);
    atomic_store(&holds, 1);
    if (!says(!pthread_create(&inside, NULL, comes_in, NULL), "a thread that stands in a callback")) return 0;
    while (!atomic_load(&is_held)) Sleep(1);
    pthread_create(&later, NULL, lets_him_go, NULL);
    core_close();
    core_answers_end();
    int ok = says(!atomic_load(&holds), "whoever ends a recording waits until it is over");
    pthread_join(later, NULL);
    pthread_join(inside, NULL);
    return ok;
}
enum { ENDS_AN_HOUR, GIVES_NUMBERS, GIVEN_AT_ONCE = 2000, HOURS_BESIDE = 5000 };
static _Atomic(u32) enough;
static u64 numbers_given;
static u64 hour_goes_by(u64 a, u64 b) { (void)a; (void)b; world.hour++; return 0; }
static u64 one_of_two_batches(u64 which) {
    static u64 words[3];
    if (which == ENDS_AN_HOUR) return enter_hourly((u64)&world, 2);
    for (u32 i = 0; i < GIVEN_AT_ONCE && !atomic_load(&enough); i++) enter_noted(++numbers_given, (u64)words);
    return 0;
}
static void *gives_numbers(void *unused) {
    (void)unused;
    while (!atomic_load(&enough)) enter_batch(GIVES_NUMBERS);
    return NULL;
}
static int beside_tests(void) {
    pthread_t beside;
    Account account;
    anew();
    core_native_bind(HOOK_batch, (u64)one_of_two_batches);
    core_native_bind(HOOK_hourly, (u64)hour_goes_by);
    core_notes_open(1);
    if (!says(core_reader_start() && core_readers_start(2, 1), "a reader for two threads that play side by side")) return 0;
    core_admit(1);
    if (!says(!pthread_create(&beside, NULL, gives_numbers, NULL), "a second thread of the game")) return 0;
    for (u32 i = 0; i < HOURS_BESIDE; i++) enter_batch(ENDS_AN_HOUR);
    atomic_store(&enough, 1);
    pthread_join(beside, NULL);
    enter_batch(ENDS_AN_HOUR);
    while (core_unread()) Sleep(1);
    core_account(&account);
    core_reader_stop();
    int ok = says(core_crew_stop(CREW_READERS), "its reader and crew come to their end");
    ok &= says(numbers_given >= HOURS_BESIDE && heard.last_number == numbers_given, "the last number of the other thread's batches is told");
    ok &= says(!heard.out_of_turn, "and each before it, once and in its turn, whichever hour ended meanwhile");
    ok &= says(account.ended == HOURS_BESIDE + 1 && !account.lost, "no hour is lost");
    if (!ok) printf("INFO %llu numbers, %llu out of turn, the last is %llu; %llu hours, %llu lost\n", (unsigned long long)numbers_given, (unsigned long long)heard.out_of_turn, (unsigned long long)heard.last_number, (unsigned long long)account.ended, (unsigned long long)account.lost);
    core_reader_close();
    core_notes_end();
    anew();
    core_native_bind(HOOK_batch, (u64)game_same);
    core_native_bind(HOOK_hourly, (u64)game_adds_two);
    return ok;
}

static int register_tests(void) {
    static State before, after;
    int ok = 1;
    uint8_t real_wide = core_wide;
    u32 has512 = 0, has_xg1 = 0;
    cpu_vector_caps(&has512, &has_xg1);
    uint8_t modes[4];
    u32 mode_count = 0;
    modes[mode_count++] = real_wide;
    if (real_wide >= 2) modes[mode_count++] = 1;
    if (has512 && has_xg1 && real_wide != 3) modes[mode_count++] = 3;
    for (u32 m = 0; m < mode_count; m++) {
        core_wide = modes[m];
        u32 max_wide = core_wide == 0 ? 0u : (core_wide >= 2 && has512) ? 2u : 1u;
        for (u32 wide = 0; wide <= max_wide; wide++) for (u32 down = 0; down < 2; down++) {
            enum { ALL_BUT_DOWN = 0xad7, DOWN = 0x400 };
            size_t width = wide == 2 ? 64 : wide == 1 ? 32 : 16;
            u64 seed = 1 + wide + 4 * m;
            uint8_t *bytes = (uint8_t *)&before;
            for (size_t i = 0; i < sizeof before; i++) { seed = seed * 6364136223846793005u + 1442695040888963407u; bytes[i] = (uint8_t)(seed >> 40); }
            before.words[RFLAGS] = ALL_BUT_DOWN | (down ? DOWN : 0);
            before.moved = 0;
            before.xinuse = 0;
            anew();
            heard.answers = IS_FOR_ANOTHER;
            walk_through(&before, &after, wide, has_xg1);
            int seen = heard.arrived == 1 && heard.stack == game_stack && heard.caller == 0x4005;
            for (u32 i = 0; i <= RFLAGS; i++) seen &= heard.last[i] == before.words[i];
            for (u32 i = 0; i < 16; i++) seen &= !memcmp(&heard.vectors[i], before.vectors[i], 8);
            int vec_ok = 1;
            for (u32 i = 0; i < 16; i++) vec_ok &= !memcmp(before.vectors[i], after.vectors[i], width);
            ok &= says(seen, "a callback finds every register as the game had it, and where its stack is");
            ok &= says(!memcmp(before.words, after.words, sizeof before.words), "the game finds every register again, and its flags");
            ok &= says(vec_ok, wide == 2 ? "and all 512 bits of zmm0 to zmm15" : wide ? "and all 256 bits of the wide ones" : "and all 128 bits of the wide ones");
            ok &= says(!memcmp(before.below, after.below, sizeof before.below) && !after.moved, "and the 128 bytes below its stack, which hasn't moved");
            if (has_xg1 && core_wide >= 1) {
                int clean_ok = wide == 0 ? (after.xinuse & 0x44) == 0 : wide == 1 ? (after.xinuse & 4) != 0 && (after.xinuse & 0x40) == 0 : (after.xinuse & 0x40) != 0;
                ok &= says(clean_ok, wide == 0 ? "wide halves stay unused when the game had not used them" : "wide halves stay in use when the game used them");
            }
            core_close();
            memset(&after, 0, sizeof after);
            walk_through(&before, &after, wide, has_xg1);
            int idle_vec = 1;
            for (u32 i = 0; i < 16; i++) idle_vec &= !memcmp(before.vectors[i], after.vectors[i], width);
            int idle_clean = !has_xg1 || (wide == 0 ? (after.xinuse & 0x44) == 0 : wide == 1 ? (after.xinuse & 4) != 0 && (after.xinuse & 0x40) == 0 : (after.xinuse & 0x40) != 0);
            int idle_ok = !memcmp(before.words, after.words, sizeof before.words) && idle_vec
                && !memcmp(before.below, after.below, sizeof before.below) && !after.moved && idle_clean;
            ok &= says(idle_ok, "the same while nobody records");
        }
    }
    core_wide = real_wide;
    return ok;
}

int shell_tests(void) {
    int ok = function_tests() & idle_tests() & escape_tests() & place_tests() & note_tests() & end_tests() & beside_tests() & register_tests();
    ok &= first_call_at_detach();
    core_close();
    return ok;
}

static void change(u64 at, u64 value) {
    world.armies[at] = value;
    for (volatile int i = 0; i < 30; i = i + 1) {}
    world.copies[at] = value;
}
static u64 game_changes(u64 at, u64 value, u64 unused) { (void)unused; change(at, value); return value; }
static u64 game_hour_passes(u64 state, u64 row) { (void)state; change(row + 1, world.hour + 1); world.hour++; return 0; }
enum { FORKS_EVERY = 100, CHILD_LIVES = 1000 };
static u32 children;
static void game_forks(void) {
    pid_t child = fork();
    if (child > 0) children++;
    if (child) return;
    u32 before = heard.before, arrived = heard.arrived;
    for (u64 i = 0; i < ARMIES; i++) { enter_both(i, i, 0); enter_another(i); game_middle(1, i); enter_hourly((u64)&world, 2); }
    Sleep(CHILD_LIVES);
    _exit(heard.before == before && heard.arrived == arrived && !atomic_load(&core_watching) ? 0 : 1);
}
static u64 game_batch(u64 times) {
    static u64 value, batches;
    if (batches++ % FORKS_EVERY == 0) game_forks();
    for (u64 i = 0; i < times; i++) enter_both(i % (ARMIES / 2), ++value, 0);
    return enter_hourly((u64)&world, 2);
}

static _Atomic(int) is_over;
static void *plays_beside(void *unused) {
    (void)unused;
    for (u64 i = 0; !atomic_load(&is_over); i++) {
        enter_both(ARMIES / 2 + i % (ARMIES / 2), i, 0);
        game_middle(i % 3, 1);
        for (volatile int wait = 0; wait < 2000; wait = wait + 1) {}
    }
    return NULL;
}
static u64 game_pauses_then_throws(u64 a, u64 b, u64 c) {
    atomic_store(&pauser_in, 1);
    while (!atomic_load(&pauser_exit)) Sleep(1);
    return game_throws(a, b, c);
}
static void *thread_pauses_then_throws(void *unused) {
    (void)unused;
    game_catches(enter_both, 1, 2, 3);
    return NULL;
}
int play_between(void) {
    char line[64];
    pthread_t worker;
    int started = 0;
    core_native_bind(HOOK_both, (u64)game_pauses_then_throws);
    while (fgets(line, sizeof line, stdin)) {
        if (!strncmp(line, "hold", 4)) {
            atomic_store(&pauser_in, 0);
            atomic_store(&pauser_exit, 0);
            if (!pthread_create(&worker, NULL, thread_pauses_then_throws, NULL)) {
                started = 1;
                while (!atomic_load(&pauser_in)) Sleep(1);
            }
            puts("held");
            fflush(stdout);
        } else if (!strncmp(line, "throw", 5)) {
            atomic_store(&pauser_exit, 1);
            if (started) { pthread_join(worker, NULL); started = 0; }
            puts("thrown");
            fflush(stdout);
        } else if (!strncmp(line, "quit", 4)) break;
    }
    if (started) { atomic_store(&pauser_exit, 1); pthread_join(worker, NULL); }
    return 0;
}
int play_broken_notes(void) {
    char line[64];
    u64 words[] = {1, 2, 77};
    core_native_bind(HOOK_hourly, (u64)game_hour_passes);
    core_native_bind(HOOK_batch, (u64)game_same);
    while (fgets(line, sizeof line, stdin)) {
        if (!strncmp(line, "rss", 3)) {
            printf("rss %llu\n", (unsigned long long)rss_kb());
            fflush(stdout);
        } else if (!strncmp(line, "fill", 4)) {
            heard.noted = 0;
            for (u64 i = 0; i < 220000; i++) enter_noted(i, (u64)words);
            for (int tries = 0; tries < 2000 && heard.noted < 220000; tries++) {
                enter_hourly((u64)&world, 2);
                enter_batch(1);
                Sleep(1);
            }
            printf("filled %llu %u\n", (unsigned long long)rss_kb(), heard.noted);
            fflush(stdout);
        } else if (!strncmp(line, "die", 3)) {
            heard.dies_in = IN_BEFORE;
            enter_both(1, 2, 3);
            puts("died");
            fflush(stdout);
        } else if (!strncmp(line, "quit", 4)) break;
    }
    return 0;
}

int play(const char *seconds) {
    pthread_t beside;
    u64 until = GetTickCount64() + 1000ull * strtoull(seconds, NULL, 10);
    core_native_bind(HOOK_both, (u64)game_changes);
    core_native_bind(HOOK_hourly, (u64)game_hour_passes);
    core_native_bind(HOOK_batch, (u64)game_batch);
    printf("environment %s\n", getenv("LD_PRELOAD") || getenv("BATTLEPLAN_COLLECTOR") ? "is ours" : "clean");
    fflush(stdout);
    if (pthread_create(&beside, NULL, plays_beside, NULL)) return 1;
    while (GetTickCount64() < until) { enter_batch(40); Sleep(1); }
    atomic_store(&is_over, 1);
    pthread_join(beside, NULL);
    u32 whole = 0;
    for (int how; wait(&how) > 0;) whole += WIFEXITED(how) && !WEXITSTATUS(how);
    printf("hours %llu\nchildren %s\n", (unsigned long long)world.hour, children && whole == children ? "whole" : "broken");
    return 0;
}
