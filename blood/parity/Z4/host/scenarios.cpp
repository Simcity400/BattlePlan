/* What can happen between the game, the recorder and the collector, each in a process of its own. */
#include "scenarios.h"
#include <algorithm>
#include <compare>
#include <psapi.h>
#include <random>
#include <tlhelp32.h>

std::wstring dll, folder;
extern "C" uint8_t game_drill[], game_repair[], game_build[], game_full_house[], game_full_house_odd[], game_passage[], game_survey[], game_world_reset[];
static const void *const places[HOOKS] = {(void *)game_set_stock, (void *)game_grant, (void *)game_levy, (void *)game_tribute, (void *)game_rename, (void *)game_strike, (void *)game_forecast,
    game_drill, game_repair, game_build, (void *)game_raze, game_full_house, game_full_house_odd, game_passage, game_survey,
    game_world_reset, (void *)game_world_delete, (void *)game_world_load, (void *)game_batch, (void *)game_hourly};
Code::Code() { for (uint32_t i = 0; i < HOOKS; i++) memcpy(bytes[i], places[i], 16); }
bool Code::same(uint32_t i) const { return !memcmp(bytes[i], places[i], 16); }
bool Code::same() const { for (uint32_t i = 0; i < HOOKS; i++) if (!same(i)) return false; return true; }
const Code original;
bool is_hooked() { return !original.same(HOURLY); }

void check_left(const Recorder &r, const char *error, const char *batches) {
    std::string status = r.status(), why = r.file(L"bin\\collector.error.txt");
    check(!GetModuleHandleW((r.bin + L"\\collector.dll").c_str()) && r.file(L"bin\\collector.resident.txt").empty(), "the DLL has left the game");
    check(original.same(), "the game has its own code back");
    check(has(status, "\"state\":\"detached\"") && has(status, (std::string("\"batch_publication\":\"") + batches + "\"").c_str()), "the last status says detached, and that batches were %s", batches);
    if (!error) check(why.empty() && has(status, "\"drain_complete\":true") && has(status, "\"error\":null"), "no error is reported");
    check(WaitForSingleObject(r.idle, 0) == WAIT_OBJECT_0, "the recorder's idle event is set");
    if (error) check(has(why, error) && has(status, "\"drain_complete\":false") && !has(status, "\"error\":null"), "the error is reported: %s", why.c_str());
}
void check_game() {
    check(truth.wrong == 0 && begun == cleaned, "the game got its own results from every call, and cleaned up after each of %lld", begun.load());
}

/* The plain way: a busy game, two recordings one after the other in one file. */
static void play() {
    Recorder r(dll, folder);
    Crowd crowd;
    Player player;
    uint64_t next = 0;
    for (int run = 0; run < 2; run++) {
        check(r.attach(), "run %d: loaded from another process and ready", run + 1);
        uint64_t before = player.hours;
        player.play(400);
        uint64_t played = player.hours - before;
        check(r.leave(), "run %d: called off, done and gone", run + 1);
        check_left(r, nullptr);
        Recording all = read_recording(r.replay);
        check(all.whole && all.sessions.size() == (size_t)run + 1, "the recording is whole");
        const Session &s = all.sessions.back();
        Verdict v = judge(s);
        check_session(s, v, 0);
        check(s.hours >= played, "all %llu hours between ready and detach are accounted for", played);
        check(s.first_number == next, "event numbers go on where the file ended (%llu)", next);
        check(v.held * 10 < v.frames, "the game went on beside %zu of %zu captures", v.frames - v.held, v.frames);
        next = s.next_number;
    }
    crowd.end();
    player.end();
    check_game();
}

/* No reader thread: each capture holds the game's thread, at a priority that must not stay. */
static void held() {
    Recorder r(dll, folder);
    Player player;
    Recorder::Lies lies;
    lies.fault = "acquisition";
    lies.ordinal = 2;
    {
        Crowd crowd;
        check(r.attach(lies), "ready without a reader thread");
        player.play(200);
        r.rehearse(AT_READ, WAIT, 1);
        check(wait_until([&] { return r.reached(AT_READ) != 0; }) && player.priority() == THREAD_PRIORITY_HIGHEST, "while a capture holds the game, its thread runs first");
        r.rehearse(AT_READ, NOTHING, 0);
        player.play(50);
        check(r.leave(), "called off, done and gone");
    }
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.held == v.frames, "all %zu captures held the game", v.frames);
    check_session(s, v, 0);
    player.end();
    check(player.raised == 0, "the game's thread has its own priority after each of %llu hours", player.hours.load());
    check_game();
}

/* A thread sits in the command batch while the hooks are placed, so nobody can say that every batch is seen. */
static void unproved() {
    Recorder r(dll, folder);
    truth.ends_with_update = true;
    std::atomic<bool> inside{false}, release{false};
    std::thread sitter([&] { Commands sit{[&] { inside = true; while (!release) Sleep(1); }, 1}; game_batch(&sit); });
    while (!inside) Sleep(1);
    Player player;
    check(r.attach(), "ready although a batch never ended");
    player.play(200);
    release = true;
    sitter.join();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr, "unproven");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.held == v.frames, "all %zu captures held the game straight after the update", v.frames);
    check_session(s, v, 0);
    player.end();
    check(player.raised == 0, "the game's thread has its own priority after each hour");
    check_game();
}

/* A mistake of ours: Blood traps at one of its places. The game notices nothing, what was recorded stays, and
 * every later hour is lost by count. */
static void trap(Place place, const char *error, bool reader) {
    Recorder r(dll, folder);
    Recorder::Lies lies;
    if (!reader) { lies.fault = "acquisition"; lies.ordinal = 2; }
    int32_t last_good;
    uint64_t hooked;
    {
        Crowd crowd(2);
        Player player;
        check(r.attach(lies), "ready");
        player.play(60);
        r.rehearse(place, TRAP, 1);
        bool stopped = wait_until([&] { return r.has_stopped(); }, 3000);
        check(stopped, "the trap stops the recording");
        if (!stopped) { r.leave(); return; }
        last_good = game_world.hour;
        hooked = player.hooked;
        check(r.wait_done() && r.wait_gone(), "the collector takes itself out, without being called off");
        hooked = player.hooked - hooked;
        check(player.play(20), "the game plays on");
        player.end();
        check(player.raised == 0, "the game's thread kept its priority");
    }
    check_left(r, error);
    Recording all = read_recording(r.replay);
    Session s = all.sessions.at(0);
    Verdict v = judge(s);
    check(all.whole && v.frames >= 50 && s.frames.back().hour <= last_good, "the recording is whole and ends with the last good hour");
    check_session(s, v, 1);
    check(s.lost + 1 >= hooked, "all %llu hours that passed until the hooks were gone are among the %llu lost ones", hooked, s.lost);
    check_game();
}

static const char *const OWN_THREAD = "the collector's own thread: trap";
/* An hour in which nothing happens but `work`, inside the batch. */
void quiet_hour(const std::function<void()> &work) {
    Commands nothing{[] {}, 0};
    Commands batch{[&] { game_hourly(&game_world, &nothing); work(); note_hour(); }, 1};
    game_batch(&batch);
}

/* Each step of the collector's own thread traps once, the first in the first session, the second in the second and
 * so on: while it prepares, while it places the hooks, and on its way out. */
static void trap_steps() {
    bool told = true, out = true, right = true, again = true;
    int64_t steps = 0;
    size_t recorded = 0;
    for (;; steps++) {
        Recorder r(dll, folder);
        Recorder::Lies lies;
        lies.fault = "teardown";
        lies.ordinal = (uint64_t)steps + 1;
        truth.hours.clear();
        bool ready = r.attach(lies);
        for (int i = 0; ready && i < 5; i++) play_hour();
        SetEvent(r.detach);
        told &= r.wait_done(8000);
        bool gone = r.wait_gone();
        std::string status = r.status(), error = r.file(L"bin\\collector.error.txt");
        if (error.empty() && ready) { again &= gone; break; }
        out &= gone && original.same() && r.is_folder_free() && r.file(L"bin\\collector.resident.txt").empty();
        told &= has(error, OWN_THREAD) && has(status, "\"state\":\"detached\"") && has(status, OWN_THREAD) && has(status, "\"drain_complete\":false");
        Recording all = read_recording(r.replay);
        right &= all.whole && (!ready || (all.sessions.size() == 1 && all.sessions[0].ended));
        for (auto &s : all.sessions) {
            Verdict v = judge(s);
            right &= v.torn + v.stale + v.holes + v.broken_hours + v.numbers == 0 && s.hours == v.frames + s.lost;
            recorded += v.frames;
        }
        if (!told || !out || !right || steps == 99) { printf("INFO step %lld: '%s' %s\n", (long long)steps + 1, error.c_str(), status.c_str()); break; }
    }
    check(told && steps >= FAMILIES * 2, "after a trap in any of the thread's %lld steps `done` comes, and the last status and the error file name the trap", (long long)steps);
    check(out, "each time the game has its own code back, the DLL is gone and the replay folder is free");
    check(right && recorded > 0, "each time the recording is right, and has its end if it had begun: %zu hours in all", recorded);
    check(again && steps < 99, "the next session, without a trap, ends without an error");
    check_game();
}

/* From one moment on every step of that thread traps, as when no memory is left. Nobody can take the hooks out any
 * more, so they pass every call on. C alone tells the recorder. */
static void trap_for_good() {
    Recorder r(dll, folder);
    Crowd crowd(2);
    Player player;
    check(r.attach(), "ready");
    player.play(30);
    r.rehearse(AT_RUNTIME, ALWAYS, 0);
    check(r.wait_done(), "`done` comes, without being called off");
    std::string status = r.status(), error = r.file(L"bin\\collector.error.txt"), resident = r.file(L"bin\\collector.resident.txt");
    check(has(status, "\"state\":\"pinned\"") && has(status, "\"drain_complete\":false") && has(status, "own thread: trap"), "the last status is C's own: %s", status.c_str());
    check(has(error, OWN_THREAD) && has(resident, "can't be taken out"), "both text files are there: %s", resident.c_str());
    check(r.is_folder_free(), "the replay folder is free");
    check(player.play(100) && !original.same(), "the game plays on through the hooks");
    crowd.end();
    player.end();
    Recording all = read_recording(r.replay);
    Verdict v = judge(all.sessions.at(0));
    check(all.whole && !all.sessions[0].ended && v.frames >= 25 && v.torn + v.stale + v.holes + v.broken_hours + v.numbers == 0, "the %zu hours before it are whole and right, and the recording has no end", v.frames);
    unsigned long long session = 0, hours = 0, lost = 0;
    const char *id = strstr(status.c_str(), "\"session\":"), *counts = strstr(status.c_str(), "\"hours\":");
    bool counted = id && counts && sscanf(id, "\"session\":%llu", &session) == 1 && sscanf(counts, "\"hours\":%llu,\"hours_lost\":%llu", &hours, &lost) == 2;
    check(counted && session == all.sessions[0].id && lost > 0 && hours >= v.frames + lost, "the hours after it are lost by count: %llu of %llu", lost, hours);
    check_game();
}

struct Caught { int refused = 0, raised = 0; };
template <class F> static void catch_refused(Caught &caught, F &call) { try { call(); } catch (const Refused &) { caught.refused++; } }
template <class F> static void catching(Caught &caught, F call) {
    __try { catch_refused(caught, call); }
    __except (GetExceptionCode() == RAISED ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) { caught.raised++; }
}
/* The game throws through our hooks after it changed a value: through one of three nested shells, two or all,
 * with a C++ exception or a plain one. */
static void escape(Mood mood, int depth, bool trapping) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 20; i++) play_hour();
    if (trapping) r.rehearse(AT_ESCAPED, TRAP, 1);
    Look before = r.look();
    int64_t written = game_world.countries[5].stock;
    Caught caught;
    bool ticking = false;
    auto write = [&] { ticking = WaitForSingleObject(r.idle, 0) == WAIT_TIMEOUT; stock_mood = mood; game_set_stock(&game_world.countries[5], 1000, 0); };
    Commands update{[&] { if (depth == 1) catching(caught, write); else write(); }, 0};
    auto hour = [&] { game_hourly(&game_world, &update); };
    Commands commands{[&] { if (depth == 2) catching(caught, hour); else hour(); }, 1};
    catching(caught, [&] { game_batch(&commands); });
    check(caught.refused == (mood == THROW) && caught.raised == (mood == RAISE), "the game caught its own exception, once, %d hooks further up", depth);
    check(game_world.countries[5].stock == written + 1000, "the value had changed before the throw");
    Look after = r.look();
    check(before.inside == 0 && after.inside == 0, "the thread is in no hook any more, so its next batch counts as the outermost");
    check(ticking && WaitForSingleObject(r.idle, 0) == WAIT_OBJECT_0, "the recorder may work again: no hour is being updated any more");
    check(after.stopped == 2, "the exception stops the recording");
    for (int i = 0; i < 5; i++) play_hour();
    check(r.wait_done(), "the collector finishes the recording by itself");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.frames >= 15 && s.lost >= 1, "%zu hours before it are kept, the hour of the exception and later ones (%llu) are lost", v.frames, s.lost);
    check_session(s, v, 2);
    wait_until([&] { return !r.file(L"bin\\collector.resident.txt").empty(); });
    std::string resident = r.file(L"bin\\collector.resident.txt"), error = r.file(L"bin\\collector.error.txt");
    check(has(r.status(), "\"state\":\"pinned\"") && has(resident, "collector stays loaded") && has(error, "threw an exception through it"), "it stays loaded and says why: %s", error.c_str());
    check(original.same(), "the game has its own code back");
    Recorder second(dll, folder + L"-second");
    second.prepare({});
    second.inject();
    check(!second.wait_ready(5000) && has(second.file(L"bin\\collector.error.txt"), "another collector already runs in this game") && second.wait_gone(), "a second collector is refused and leaves");
    for (int i = 0; i < 20; i++) play_hour();
    check(truth.wrong == 0 && begun == cleaned, "the game got its own results, and cleaned up after each of %lld calls", begun.load());
}

/* Walks the stack from here to the thread's first frame, as Windows does for the next exception. */
static __declspec(noinline) bool walks_to_the_start(HMODULE through) {
    CONTEXT context;
    RtlCaptureContext(&context);
    bool passed = false;
    for (int frames = 0; frames < 200 && context.Rip; frames++) {
        DWORD64 base, frame;
        HMODULE module = nullptr;
        void *data;
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const wchar_t *)context.Rip, &module);
        passed |= module && module == through;
        auto entry = RtlLookupFunctionEntry(context.Rip, &base, nullptr);
        if (!entry) return false;
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, context.Rip, entry, &context, &data, &frame, nullptr);
    }
    return passed && !context.Rip;
}
/* A destructor of the game waits in the middle of an exception whose way led through our frame. */
static std::atomic<bool> unwinding, go_on, walked;
static HMODULE through;
struct Slow { ~Slow() { unwinding = true; while (!go_on) Sleep(1); walked = walks_to_the_start(through); } };
static void passing() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    through = r.module;
    std::atomic<bool> caught{false};
    std::thread thrower([&] { try { Slow slow; stock_mood = THROW; game_set_stock(&game_world.countries[1], 1, 0); } catch (const Refused &) { caught = true; } });
    check(wait_until([] { return unwinding.load(); }), "an exception is on its way through the hook");
    SetEvent(r.detach);
    check(r.wait_done(), "called off in the middle of it, the recording is finished");
    check(!r.wait_gone(1500), "the DLL stays while Windows unwinds through its frame");
    check(has(r.file(L"bin\\collector.resident.txt"), "may still be unwinding"), "it says why it stays");
    go_on = true;
    thrower.join();
    check(caught && walked, "a walk of the stack passes our frame and reaches the thread's start, and the game catches its exception");
    for (int i = 0; i < 20; i++) play_hour();
    check_game();
}

/* A game thread waits at the gate and gets no turn while the collector is called off. */
static void parked() {
    Recorder r(dll, folder);
    Player player;
    check(r.attach(), "ready");
    player.play(20);
    r.rehearse(AT_READ, WAIT, 1);
    check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture is under way");
    std::atomic<bool> through_gate{false};
    std::thread waiter([&] { set_stock(3, 1, 0); through_gate = true; });
    check(wait_until([&] { return r.look().waiting == 2; }) && !through_gate, "the game's thread and another one wait at the gate");
    check(r.look().reader_priority == THREAD_PRIORITY_ABOVE_NORMAL, "because they wait, the reader goes before them");
    SuspendThread(waiter.native_handle());
    SetEvent(r.detach);
    Sleep(50);
    r.rehearse(AT_READ, NOTHING, 0);
    check(!r.wait_gone(1500), "called off, the DLL stays as long as one thread is still at the gate");
    ResumeThread(waiter.native_handle());
    waiter.join();
    check(through_gate && r.wait_done() && r.wait_gone(), "once that thread is through, the DLL leaves");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    player.end();
    check_game();
}

/* The same, but the thread that threw has ended before anybody asks. It took its frames with it. */
static void ended() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    std::thread([] { try { stock_mood = THROW; game_set_stock(&game_world.countries[1], 1, 0); } catch (const Refused &) {} }).join();
    check(r.wait_done() && r.wait_gone(), "the thread of the exception is gone, so the DLL can go too");
    check_left(r, "threw an exception through it");
    check_game();
}

/* A writer whose call went wrong after it had changed a value nobody else touches: it threw, or our callback
 * for it trapped. Whatever the recording says from then on must not be the old value. */
static void stale(bool throws) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    if (throws) stock_mood = THROW; else r.rehearse(AT_BEFORE, TRAP, 1);
    try { game_set_stock(&game_world.countries[QUIET_ROW], 5000, 0); } catch (const Refused &) {}
    for (int i = 0; i < 10; i++) play_hour();
    SetEvent(r.detach);
    check(r.wait_done(), "done");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.stale == 0, "no frame has the old value: %zu frames, %llu hours lost", v.frames, s.lost);
    check(s.stopped != 0, "the recording stopped there");
}

static __declspec(noinline) void sleep_over_old_words();
/* A writer was in the middle of a change when its hook was placed, and stays there. The gate doesn't see it, nor does
 * any mark, so nothing may be read before it is out. `foreign`: it waits in generated code that Windows can't unwind,
 * with a word on the stack that looks like the way back into a function with a large frame. */
static void straggler(bool foreign) {
    Recorder r(dll, folder);
    std::atomic<bool> go{false}, there{false};
    /* push rdx; again: pause; cmp byte [rcx], 0; je again; pop rdx; ret */
    static const uint8_t code[] = {0x52, 0xf3, 0x90, 0x80, 0x39, 0, 0x74, 0xf9, 0x5a, 0xc3};
    void *page = VirtualAlloc(nullptr, sizeof code, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
    memcpy(page, code, sizeof code);
    auto wait_there = (void (*)(const std::atomic<bool> *, const void *))page;
    std::function<void()> wait = [&] {
        there = true;
        if (foreign) wait_there(&go, (uint8_t *)(void *)sleep_over_old_words + 40);
        while (!go) Sleep(1);
    };
    std::thread late([&] { stock_does = &wait; set_stock(QUIET_ROW, 5000, 0); });
    while (!there) Sleep(1);
    check(r.attach(), "ready although a writer is under way");
    int32_t first = game_world.hour + 1;
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(5); }
    int32_t out = game_world.hour;
    go = true;
    late.join();
    check(wait_until([&] { return r.look().admitted != 0; }, 30000), "once it is out, captures begin");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    if (s.frames.empty()) printf("INFO stopped %u, status %s, error '%s'\n", s.stopped, r.status().c_str(), r.file(L"bin\\collector.error.txt").c_str());
    check(v.torn == 0, "its half-done change was never read: %zu torn values", v.torn);
    check(v.stale == 0 && v.frames >= 9, "what it wrote unseen is in every one of the %zu frames", v.frames);
    check(has(r.status(), "\"batch_publication\":\"proven\""), "every batch is seen, so captures go on beside the game");
    /* The last hour before that still stood in the game's memory, so it may be the first one read. */
    check(!s.frames.empty() && s.frames[0].hour >= out && s.frames[0].lost_before == (uint64_t)(s.frames[0].hour - first), "the hours until then are lost by count: the first frame has %llu before it", s.frames.empty() ? 0 : s.frames[0].lost_before);
    check(v.broken_hours + v.holes + v.numbers == 0 && s.hours == v.frames + s.lost, "each of %llu hours is a frame or counted as lost (%llu)", s.hours, s.lost);
    check_game();
}

/* Threads that must not keep captures waiting while the hooks go in: one sleeps for good after it has called a hooked
 * function, whose way back still lies on its stack in a place that nobody has written since; another begins a call of
 * one through the hook, right after that stands, and sleeps in the middle of it. */
static std::atomic<int> asleep;
static std::atomic<bool> awake;
static __declspec(noinline) void sleep_over_old_words() {
    /* As deep as the call was, and never written. */
    uint64_t old[500];
    uint64_t *volatile keep = old;
    asleep++;
    while (!awake) Sleep(1);
    (void)keep;
}
static size_t words_into(const void *function, HANDLE thread) {
    CONTEXT c{};
    MEMORY_BASIC_INFORMATION stack;
    size_t found = 0;
    c.ContextFlags = CONTEXT_CONTROL;
    SuspendThread(thread);
    GetThreadContext(thread, &c);
    VirtualQuery((void *)c.Rsp, &stack, sizeof stack);
    for (auto at = (uint64_t *)c.Rsp; at < (uint64_t *)((uint8_t *)stack.BaseAddress + stack.RegionSize); at++) found += *at > (uint64_t)function && *at < (uint64_t)function + 400;
    ResumeThread(thread);
    return found;
}
static void sleeper() {
    Recorder r(dll, folder);
    std::thread old([] { Commands nothing{[] {}, 0}; game_hourly(&game_world, &nothing); sleep_over_old_words(); });
    while (!asleep) Sleep(1);
    size_t words = words_into((void *)game_hourly, old.native_handle());
    std::atomic<bool> stop{false};
    /* Sleeps in one hooked call after the other. The first of them may begin before the hook stands, and ends soon. */
    std::thread busy([&] { std::function<void()> nap = [] { Sleep(20); }; while (!stop) { stock_does = &nap; set_stock(QUIET_ROW, 1, 0); } });
    bool ready = r.attach();
    Look l = r.look();
    check(ready && words > 0 && l.admitted, "what an old call left on a stack is no reason to wait (%zu words)", words);
    check(has(r.status(), "\"batch_publication\":\"proven\""), "a thread that sleeps in a hooked call is no reason to wait");
    stop = awake = true;
    busy.join();
    old.join();
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

/* There is no memory for a finished frame, once. Its hour is lost; the values it held must not be. */
static void frame_memory() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.rehearse(AT_FRAME, TRAP, 1);
    quiet_hour([] { set_stock(QUIET_ROW, 5000, 0); });
    check(wait_until([&] { return r.reached(AT_FRAME) != 0; }), "the frame with the change found no memory");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.stale == 0, "the next frame has what the lost one held: %zu old values in %zu frames", v.stale, v.frames);
    check(s.lost >= 1 && s.stopped == 0 && v.torn + v.broken_hours == 0 && s.hours == v.frames + s.lost, "its hour is counted as lost: %llu of %llu", s.lost, s.hours);
    check_game();
}

/* Two functions of the game with marks that `before` can't name a row for: of one the result names it, of the other
 * nothing does. */
static void unnamed() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    auto quiet = [&] { for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); } };
    quiet();
    quiet_hour([] { grant(QUIET_ROW, 5000); });
    r.settle();
    quiet();
    quiet_hour([] { game_levy(&game_world, 7000); });
    r.settle();
    quiet();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.stale == 0 && s.lost == 0 && v.frames == 11, "neither change is missing: %zu old values in %zu frames", v.stale, v.frames);
    size_t whole = 0;
    for (size_t i = 1; i < s.frames.size(); i++) whole += !s.frames[i].carried;
    check(whole == 1, "a row that only the result names is marked alone; when nobody names one, all %u are read (%zu time)", ROWS, whole);
    check_game();
}

/* The hourly update runs in the middle of a writer, on the same thread, and an older hour is still unread. */
static void within() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    Commands nothing{[] {}, 0};
    std::function<void()> update = [&] { game_hourly(&game_world, &nothing); note_hour(); };
    update();
    stock_does = &update;
    set_stock(QUIET_ROW, 5000, 0);
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn == 0, "the half-done change was not read: %zu frames, %llu hours lost", v.frames, s.lost);
    check(s.lost == 1, "the hour that nobody could read is lost, and only that one");
    check_session(s, v, 0);
    check_game();
}

/* An hour is still unread when the hourly hook goes, and the next update, which nobody sees, writes over it. */
static void overrun() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    std::atomic<bool> go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 5, 0); });
    while (!there) Sleep(1);
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    game_batch(&update);
    Sleep(50);
    SetEvent(r.detach);
    check(wait_until([] { return !is_hooked(); }), "a slow writer keeps the last hour from being read, and the hourly hook is out");
    go = true;
    slow.join();
    game_batch(&update);
    check(r.wait_done() && r.wait_gone(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.broken_hours == 0 && s.lost == 1, "the hour that was written over is lost, not mistaken for the next: %zu frames, %llu lost", v.frames, s.lost);
    check_session(s, v, 0);
    check_game();
}

/* Two threads are in batches. A slow writer has kept hour N from being read. The first thread leaves its batch, shuts
 * the gate and asks the reader for N. Before that has seen every writer out, the second thread goes through the next
 * update, for it was in its batch already. Now N is gone, and the reader has N+1 before it. */
static void double_hour() {
    constexpr int attempts = 5;
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    int32_t first = game_world.hour + 1;
    for (int attempt = 0; attempt < attempts; attempt++) {
        for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
        std::atomic<bool> there{false}, go{false}, sits{false}, leave{false};
        std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
        std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
        while (!there) Sleep(1);
        quiet_hour();
        wait_until([&] { return !r.look().gate; });
        std::thread other([&] { Commands sit{[&] { sits = true; while (!leave) YieldProcessor(); }, 1}; game_batch(&sit); });
        while (!sits) Sleep(1);
        go = true;
        slow.join();
        Commands nothing{[] {}, 0};
        Commands next{[&] {
            r.rehearse(AT_GATE, WAIT, 1);
            leave = true;
            wait_until([&] { return r.reached(AT_GATE) != 0; }, 30000);
            game_hourly(&game_world, &nothing);
            note_hour();
        }, 1};
        game_batch(&next);
        r.rehearse(AT_GATE, NOTHING, 0);
        other.join();
        wait_until([&] { return !r.look().gate; }, 30000);
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    std::map<int32_t, int> seen;
    size_t twice = 0, missing = 0;
    for (auto &f : s.frames) twice += seen[f.hour]++ != 0;
    for (int32_t hour = first; hour <= game_world.hour; hour++) missing += !seen.count(hour);
    check(twice == 0, "no hour is recorded twice: %zu of %zu are", twice, s.frames.size());
    check(missing >= attempts && missing == s.lost, "%zu hours were written over before they could be read, and %llu are counted as lost", missing, s.lost);
    check(v.torn + v.stale + v.holes + v.numbers + v.broken_hours == 0 && s.stopped == 0 && s.hours == v.frames + s.lost, "the %zu frames are right, and each says how many hours are lost before it", v.frames);
    check_game();
}

/* Several threads are in batches at once, nested ones too, while the hours pass; called off at any moment. They begin
 * once the hooks stand: while they run, nobody could prove that every batch is seen. */
static void crowded() {
    std::minstd_rand random(5);
    size_t frames = 0, wrong = 0;
    uint64_t lost = 0;
    bool left = true;
    for (int round = 0; round < 8; round++) {
        Recorder r(dll, folder);
        truth.hours.clear();
        std::atomic<bool> stop{false};
        std::vector<std::thread> batchers;
        Crowd crowd(2);
        Player player;
        left &= r.attach();
        for (uint32_t t = 0; t < 3; t++) batchers.emplace_back([&, t] {
            std::minstd_rand dice(t + 1);
            auto pause = [&](uint32_t most) { for (uint32_t i = dice() % most; i; i--) YieldProcessor(); };
            while (!stop) {
                Commands inner{[&] { set_stock(dice() % QUIET_ROW, 1, dice() % 300); }, 2};
                Commands outer{[&] { set_stock(dice() % QUIET_ROW, 1, 50); if (dice() % 4 == 0) game_batch(&inner); pause(20000); set_stock(dice() % QUIET_ROW, 1, 50); }, 5};
                game_batch(&outer);
                pause(3000);
            }
        });
        Sleep(20 + (DWORD)(random() % 100));
        left &= r.leave() && has(r.status(), "\"batch_publication\":\"proven\"");
        stop = true;
        for (auto &t : batchers) t.join();
        crowd.end();
        player.end();
        Session s = read_recording(r.replay).sessions.at(0);
        Verdict v = judge(s);
        frames += v.frames;
        lost += s.lost;
        size_t bad = v.torn + v.stale + v.holes + v.numbers + v.broken_hours + (s.hours != v.frames + s.lost);
        if (bad) printf("INFO round %d: torn %zu stale %zu holes %zu numbers %zu hours %zu, %llu hours, %zu frames, %llu lost\n", round, v.torn, v.stale, v.holes, v.numbers, v.broken_hours, s.hours, v.frames, s.lost);
        wrong += bad;
    }
    check(left, "8 times ready, with batches proven, done and gone");
    check(wrong == 0 && frames > 20, "with four threads in batches at once, %zu frames are right and %llu hours are counted as lost", frames, lost);
    check_game();
}

/* A thread of the game ends itself in the middle of the hourly update, between the two halves of a change. No frame
 * may hold what it left. */
static void exit_inside() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    HANDLE thread = CreateThread(nullptr, 0, [](void *) -> DWORD {
        static const std::function<void()> exits = [] { ExitThread(0); };
        static Commands update{[] { stock_does = &exits; game_set_stock(&game_world.countries[QUIET_ROW], 5000, 0); }, 0};
        game_hourly(&game_world, &update);
        return 0;
    }, nullptr, 0, nullptr);
    WaitForSingleObject(thread, 5000);
    CloseHandle(thread);
    check(WaitForSingleObject(r.idle, 0) == WAIT_OBJECT_0, "the recorder may work again: no hour is being updated any more");
    for (int i = 0; i < 5; i++) quiet_hour();
    check(wait_until([&] { return r.has_stopped(); }, 1000), "the recording stops");
    check(r.leave(), "done and gone");
    check_left(r, "its thread ended in the middle of it");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 2);
    check(truth.wrong == 0, "the game got its own results from every other call");
}

/* Called off in the middle of an hourly update that outlasts the wait for the last hour. It began under our hook. */
static void inside_update() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    std::atomic<bool> inside{false}, go{false};
    std::thread thread([&] {
        Commands waits{[&] { inside = true; while (!go) Sleep(1); }, 0};
        Commands batch{[&] { game_hourly(&game_world, &waits); note_hour(); }, 1};
        game_batch(&batch);
    });
    while (!inside) Sleep(1);
    SetEvent(r.detach);
    Sleep(1500);
    go = true;
    thread.join();
    check(r.wait_done() && r.wait_gone(), "called off in the middle of an update, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == s.frames.size() + 1 && s.lost == 1, "that hour is counted, and lost: %zu frames, %llu hours", s.frames.size(), s.hours);
    check_session(s, judge(s), 0);
    check_game();
}

/* The recording is cut off in the middle of a long record, as by a power failure. The next session goes on behind the
 * last whole one, and is too short to cover what is left of the other. */
static void cut() {
    Recorder r(dll, folder);
    for (int run = 0; run < 2; run++) {
        check(r.attach(), "run %d: ready", run + 1);
        for (int i = 0; i < (run ? 5 : 20); i++) play_hour();
        r.settle();
        if (!run) quiet_hour([] { for (int i = 0; i < 3000; i++) strike(0, truth.struck[0] + 1); });
        check(r.leave(), "run %d: called off, done and gone", run + 1);
        if (run) break;
        HANDLE f = CreateFileW((r.replay + L"\\proof.recording").c_str(), GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
        SetFilePointer(f, -100, nullptr, FILE_END);
        SetEndOfFile(f);
        CloseHandle(f);
    }
    Recording all = read_recording(r.replay);
    check(all.whole && all.sessions.size() == 2 && !all.sessions[0].ended && all.sessions[1].ended, "both sessions are there, the first without its end");
    Verdict first = judge(all.sessions[0]), second = judge(all.sessions[1]);
    check(first.frames >= 19 && first.events > 0 && all.sessions[1].first_number == first.events, "event numbers go on behind the last one in the file (%zu)", first.events);
    check_session(all.sessions[1], second, 0);
    check_game();
}

/* A thread stands at the first instruction of our code, where no count has seen it yet. */
static void standing() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    /* A call under way keeps the DLL there until every hook is out and the other thread stands where it must be seen. While a
     * hook over a call through a table stands, a thread in our code would already keep that hook in the game. */
    std::atomic<bool> stop{false}, go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread caller([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
    std::thread walker([&] { while (!stop) YieldProcessor(); });
    while (!there) Sleep(1);
    auto inside_ours = (DWORD64)r.look_at;
    HANDLE thread = walker.native_handle();
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " spool_finished"); }, 20000), "called off, it takes every hook out although a call is under way");
    alignas(16) CONTEXT away{}, here;
    away.ContextFlags = CONTEXT_FULL;
    SuspendThread(thread);
    GetThreadContext(thread, &away);
    here = away;
    here.Rip = inside_ours;
    SetThreadContext(thread, &here);
    go = true;
    caller.join();
    check(!r.wait_gone(1500), "the DLL stays as long as a thread stands in it");
    SetThreadContext(thread, &away);
    ResumeThread(thread);
    check(r.wait_done() && r.wait_gone(), "once that thread is elsewhere, the DLL leaves");
    stop = true;
    walker.join();
    check_left(r, nullptr);
    check_game();
}

/* A thread that began in our code has not ended. */
static void lingering() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    HANDLE thread = CreateThread(nullptr, 0, (LPTHREAD_START_ROUTINE)(void *)r.look_at, malloc(256), CREATE_SUSPENDED, nullptr);
    SetEvent(r.detach);
    bool done = r.wait_done();
    std::string resident = r.file(L"bin\\collector.resident.txt");
    check(done && has(resident, "threads of the collector are still running"), "done, but it stays: %s", resident.c_str());
    ResumeThread(thread);
    check(WaitForSingleObject(thread, 5000) == WAIT_OBJECT_0, "that thread finds its code still there");
    CloseHandle(thread);
    check_game();
}

static size_t private_bytes() {
    PROCESS_MEMORY_COUNTERS_EX c{};
    c.cb = sizeof c;
    GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&c, sizeof c);
    return c.PrivateUsage;
}
static DWORD handles() { DWORD n = 0; GetProcessHandleCount(GetCurrentProcess(), &n); return n; }
static int threads() {
    THREADENTRY32 entry{};
    entry.dwSize = sizeof entry;
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    int count = 0;
    for (BOOL more = Thread32First(all, &entry); more; more = Thread32Next(all, &entry)) count += entry.th32OwnerProcessID == GetCurrentProcessId();
    CloseHandle(all);
    return count;
}

/* Threads that Blood allocated and slept on end before, while and after the DLL goes. */
static void ending() {
    constexpr int cycles = 25, early = 4, late = 12;
    bool ready = true, gone = true, registered = true, ran = true;
    DWORD first_handles = 0;
    for (int cycle = 0; cycle < cycles; cycle++) {
        Recorder r(dll, folder);
        ready &= r.attach();
        r.rehearse(AT_SLEEP, ALWAYS, 0);
        std::atomic<int> used{0};
        std::atomic<bool> early_go{false}, go{false};
        std::vector<std::thread> all;
        for (int t = 0; t < early + late; t++) all.emplace_back([&, t] {
            char name[] = "0/1 a thread that ends";
            game_rename(&game_world.countries[t], name, sizeof name - 1);
            game_strike((uint32_t)t, 1, 1, 1, 1, 1, 1);
            used++;
            std::atomic<bool> &mine = t < early ? early_go : go;
            while (!mine) Sleep(1);
            if (t < early) return;
            LARGE_INTEGER second, from, now;
            QueryPerformanceFrequency(&second);
            QueryPerformanceCounter(&from);
            do QueryPerformanceCounter(&now); while (now.QuadPart - from.QuadPart < second.QuadPart * (t - early) / 250);
        });
        while (used < early + late) Sleep(1);
        Look before = r.look();
        early_go = true;
        for (int t = 0; t < early; t++) all[t].join();
        Look after = r.look();
        registered &= after.callbacks_asked == 2;
        ran &= after.callbacks_run - before.callbacks_run == 2 * early;
        go = true;
        gone &= r.leave();
        for (int t = early; t < early + late; t++) all[t].join();
        r.close();
        if (cycle == 4) first_handles = handles();
    }
    check(ready && gone, "%d times ready and gone while %d threads ended", cycles, late);
    check(registered && ran, "Blood asked for both of its thread-end callbacks, and both ran for each of %d threads that ended in time", early);
    check(handles() <= first_handles, "the threads left no handle behind: %lu then, %lu now", first_handles, handles());
    check(original.same(), "the game has its own code back");
    check(true, "no thread fell into memory that was gone");
}

/* A hundred times in one game, with its threads calling in all the time. */
static void repeat() {
    constexpr int cycles = 100, settled = 20;
    bool ok = true;
    /* One look at the memory says little while the game's own threads work, so the least of twenty counts. */
    size_t early = SIZE_MAX, late = SIZE_MAX;
    DWORD first_handles = 0;
    int first_threads = 0;
    Crowd crowd(2);
    for (int cycle = 0; cycle < cycles; cycle++) {
        Recorder r(dll, folder);
        ok &= r.attach();
        for (int i = 0; i < 5; i++) play_hour();
        ok = ok && r.leave() && r.file(L"bin\\collector.resident.txt").empty() && r.file(L"bin\\collector.error.txt").empty();
        /* Reading a recording makes the test's own heap grow and shrink by megabytes, so later on the status has to do. */
        if (cycle < settled) {
            Recording all = read_recording(r.replay);
            ok &= all.whole && all.sessions.size() == 1 && all.sessions[0].ended && all.sessions[0].hours >= 5;
        }
        ok &= has(r.status(), "\"state\":\"detached\"") && has(r.status(), "\"drain_complete\":true");
        truth.hours.clear();
        r.close();
        if (!ok) break;
        if (cycle == settled - 1) { first_handles = handles(); first_threads = threads(); }
        if (cycle >= settled && cycle < 2 * settled) early = (std::min)(early, private_bytes());
        if (cycle >= cycles - settled) late = (std::min)(late, private_bytes());
    }
    double grown = ((double)late - (double)early) / 1024 / (cycles - 2 * settled);
    check(ok, "%d times attached, recorded and gone", cycles);
    check(threads() == first_threads, "no thread is left: %d", threads());
    check(handles() <= first_handles, "no handle is left: %lu then, %lu now", first_handles, handles());
    check(grown < 16, "no memory is left: %.2f KiB for each time", grown);
    check(original.same(), "the game has its own code back");
}

/* Sessions that must not begin. Each leaves its reason, no change in the game, and nothing in the way of the next. */
static void refuse() {
    struct Case { const char *name, *error; Recorder::Lies lies; };
    Recorder::Lies other_start, other_process, bad_witness, cancelled, no_spool, no_phase, other_game, other_dll, other_boundary, sampler;
    other_game.game = other_dll.collector = other_boundary.boundary = sampler.sampler = true;
    other_start.start = 1;
    other_process.process = 4;
    bad_witness.witness = true;
    cancelled.cancel = true;
    no_spool.fault = "acquisition";
    no_phase.fault = "elsewhere";
    const Case cases[] = {
        {"another start time", "process creation time differs", other_start},
        {"another process", "names another session or process", other_process},
        {"a damaged witness", "witness identity invalid", bad_witness},
        {"a cancelled session", "recording cancelled", cancelled},
        {"no spool thread", "the spool thread can't start", no_spool},
        {"an unknown fault", "alloc_fault names an unsupported phase", no_phase},
        {"another game", "executable identity differs from running build", other_game},
        {"another DLL", "collector DLL hash differs from session identity", other_dll},
        {"another boundary", "sample boundary differs", other_boundary},
        {"a sampler", "worker_sampler requested", sampler},
    };
    Recorder r(dll, folder);
    for (auto &c : cases) {
        r.prepare(c.lies);
        r.inject();
        bool refused = !r.wait_ready(5000) && r.wait_gone();
        std::string why = r.file(L"bin\\collector.error.txt");
        check(refused && has(why, c.error) && original.same(), "%s is refused: %s", c.name, why.c_str());
    }
    HANDLE lock = CreateFileW((r.replay + L"\\finalize.lock").c_str(), GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    r.prepare({});
    r.inject();
    check(!r.wait_ready(400) && r.file(L"bin\\collector.error.txt").empty(), "while the replay folder is locked it waits");
    SetEvent(r.detach);
    check(r.wait_gone() && has(r.file(L"bin\\collector.error.txt"), "recording cancelled"), "called off while it waits, it leaves");
    CloseHandle(lock);
    DeleteFileW((r.replay + L"\\proof.recording").c_str());
    check(r.attach(), "after all that a proper session starts");
    for (int i = 0; i < 30; i++) play_hour();
    check(r.leave(), "and ends");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    FILE *f = _wfopen((r.replay + L"\\proof.recording").c_str(), L"r+b");
    fseek(f, 40, SEEK_SET);
    fputc(0x55, f);
    fclose(f);
    r.prepare({});
    r.inject();
    check(!r.wait_ready(5000) && has(r.file(L"bin\\collector.error.txt"), "event numbers are unknown") && r.wait_gone(), "a damaged recording is not continued");
    check_game();
}

/* Hours whose memory can't be read are lost, and the next frame says how many. */
static void unreadable() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    Country *countries = game_world.countries;
    auto play_blind = [&](int hours) {
        for (int i = 0; i < hours; i++) {
            Commands update{[] {}, 0};
            /* The countries lie elsewhere from the end of the batch to the start of the next. */
            Commands blind{[&] { game_world.countries = countries; game_hourly(&game_world, &update); truth.hours[game_world.hour] = truth.hours[game_world.hour - 1]; game_world.countries = (Country *)0x10000; }, 1};
            game_batch(&blind);
            Commands restore{[&] { game_world.countries = countries; }, 1};
            game_batch(&restore);
        }
    };
    play_blind(3);
    set_stock(7, 100, 0);
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t jumps = 0;
    for (auto &f : s.frames) jumps += f.lost_before == 3;
    check(jumps == 1 && v.lost == 3, "three hours were unreadable, and the next frame accounts for three before its own");
    check_session(s, v, 0);
    check_game();
}

/* ---- memory that is refused ---- */
static std::atomic<int64_t> asked, refuse_from, refuse_count, refused;
static decltype(&HeapAlloc) real_alloc;
static decltype(&HeapReAlloc) real_realloc;
static decltype(&VirtualAllocEx) real_reserve;
static bool refuses() { int64_t n = ++asked - refuse_from; bool no = n >= 0 && n < refuse_count; refused += no; return no; }
static LPVOID WINAPI poor_alloc(HANDLE heap, DWORD flags, SIZE_T size) { return refuses() ? nullptr : real_alloc(heap, flags, size); }
static LPVOID WINAPI poor_realloc(HANDLE heap, DWORD flags, LPVOID old, SIZE_T size) { return refuses() ? nullptr : real_realloc(heap, flags, old, size); }
static LPVOID WINAPI poor_reserve(HANDLE process, LPVOID at, SIZE_T size, DWORD type, DWORD protect) { return refuses() ? nullptr : real_reserve(process, at, size, type, protect); }
/* Puts `with` in the place of one function that the DLL imports from Windows. */
template <class F> static void replace_import(HMODULE module, const char *name, F with, F &was) {
    auto base = (uint8_t *)module;
    auto headers = (IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    for (auto from = (IMAGE_IMPORT_DESCRIPTOR *)(base + headers->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress); from->Name; from++) {
        auto names = (IMAGE_THUNK_DATA *)(base + from->OriginalFirstThunk), slots = (IMAGE_THUNK_DATA *)(base + from->FirstThunk);
        for (; names->u1.AddressOfData; names++, slots++) {
            if (names->u1.Ordinal & IMAGE_ORDINAL_FLAG || strcmp(((IMAGE_IMPORT_BY_NAME *)(base + names->u1.AddressOfData))->Name, name)) continue;
            DWORD old;
            VirtualProtect(slots, sizeof *slots, PAGE_READWRITE, &old);
            was = (F)slots->u1.Function;
            slots->u1.Function = (ULONGLONG)with;
            VirtualProtect(slots, sizeof *slots, old, &old);
            return;
        }
    }
    check(false, "the DLL imports %s", name);
}
/* From the `from`th request on, `count` requests of the DLL for memory are refused. */
static void refuse_memory(HMODULE module, int64_t from, int64_t count) {
    refused = 0;
    refuse_count = count;
    refuse_from = asked + from;
    replace_import(module, "HeapAlloc", poor_alloc, real_alloc);
    replace_import(module, "HeapReAlloc", poor_realloc, real_realloc);
    replace_import(module, "VirtualAllocEx", poor_reserve, real_reserve);
}
void refuse_all(HMODULE module, int64_t from) { refuse_memory(module, from, INT64_MAX / 2); }
/* Events may be missing, but only where an hour is counted as lost or the recording stopped. */
static size_t count_wrong(const Session &s, const Verdict &v) {
    bool says_so = s.lost || s.stopped || !s.ended;
    return v.torn + v.stale + v.broken_hours + (s.ended && s.hours != v.frames + s.lost) + (says_so ? 0 : v.holes + v.numbers);
}
/* One request of the DLL for memory is refused while it records, another one in each session. */
static void poor() {
    constexpr int sessions = 30;
    size_t frames = 0, wrong = 0, met = 0;
    bool left = true;
    for (int n = 1; n <= sessions && left; n++) {
        Recorder r(dll, folder);
        truth.hours.clear();
        Crowd crowd(2);
        left &= r.attach();
        /* Without memory for its record a thread can't be counted, and the DLL must stay. That is `poor-thread`. */
        for (auto &known : crowd.calls) wait_until([&] { return known > 100; });
        for (int i = 0; i < 4; i++) play_hour();
        refuse_memory(r.module, n, 1);
        for (int i = 0; i < 12; i++) { play_hour(); if (i % 4 == 0) Sleep(1); }
        left = left && r.leave() && r.is_folder_free();
        crowd.end();
        met += refused != 0;
        Session s = read_recording(r.replay).sessions.at(0);
        Verdict v = judge(s);
        frames += v.frames;
        size_t bad = count_wrong(s, v) + !s.ended;
        if (bad || !left) printf("INFO request %d: torn %zu stale %zu holes %zu numbers %zu hours %zu, %llu hours, %zu frames, %llu lost, stopped %u, '%s' '%s'\n", n, v.torn, v.stale, v.holes, v.numbers, v.broken_hours, s.hours, v.frames, s.lost, s.stopped, r.file(L"bin\\collector.error.txt").c_str(), r.file(L"bin\\collector.resident.txt").c_str());
        wrong += bad;
    }
    check(left && met > sessions / 2, "in %d sessions one request for memory was refused (%zu times it came to that), and each ended, with `done` and a free folder", sessions, met);
    check(wrong == 0 && frames > 100, "none of their %zu frames is wrong, and every hour is a frame or counted as lost", frames);
    check_game();
}
/* There is no memory for the record of a thread that comes in for the first time. Nobody can count it, so the recording
 * stops and the DLL stays; the thread gets through all the same. */
static void poor_thread() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.settle_status();
    refuse_memory(r.module, 1, INT64_MAX / 2);
    std::thread([] { set_stock(QUIET_ROW, 5000, 0); }).join();
    refuse_count = 0;
    for (int i = 0; i < 5; i++) play_hour();
    check(r.wait_done() && r.is_folder_free(), "the recording stops, `done` comes, and the folder is free");
    check(has(r.status(), "\"state\":\"pinned\"") && has(r.file(L"bin\\collector.resident.txt"), "a thread that couldn't be counted") && has(r.file(L"bin\\collector.error.txt"), "a new thread: no memory for its record"), "it stays loaded and says why: %s", r.file(L"bin\\collector.resident.txt").c_str());
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 3);
    check_game();
}
/* The disk has room for only a part of a record. */
static std::atomic<bool> full_disk;
static decltype(&WriteFile) real_write;
static BOOL WINAPI part_write(HANDLE file, LPCVOID bytes, DWORD size, LPDWORD written, LPOVERLAPPED how) {
    if (!full_disk.exchange(false)) return real_write(file, bytes, size, written, how);
    real_write(file, bytes, size - 30, written, how);
    SetLastError(ERROR_DISK_FULL);
    return FALSE;
}
static void part_written() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    replace_import(r.module, "WriteFile", part_write, real_write);
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    Sleep(50);
    full_disk = true;
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(2); }
    check(r.wait_done() && r.wait_gone(), "the collector takes itself out");
    check_left(r, "the recording can't be written: Windows error 112");
    Recording all = read_recording(r.replay);
    check(all.whole && all.sessions.at(0).frames.size() == 10, "the part is taken back, so the recording is whole");
    check_session(all.sessions[0], judge(all.sessions[0]), 4);
    check(r.attach(), "the next session goes on with it");
    for (int i = 0; i < 5; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    all = read_recording(r.replay);
    check(all.whole && all.sessions.size() == 2 && all.sessions[1].first_number == all.sessions[0].next_number, "event numbers go on where the first one ended");
    check_game();
}
/* From one request on every one is refused, for good. */
static void poor_for_good() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    const wchar_t *from = _wgetenv(L"REFUSE_FROM");
    {
        Crowd crowd(2);
        refuse_memory(r.module, from ? _wtoi(from) : 12, INT64_MAX / 2);
        for (int i = 0; i < 25; i++) { play_hour(); Sleep(1); }
        SetEvent(r.detach);
        check(r.wait_done(), "`done` comes although %lld requests for memory were refused", (long long)refused.load());
    }
    std::string status = r.status(), error = r.file(L"bin\\collector.error.txt");
    check(!has(status, "\"state\":\"recording\"") && has(status, "\"drain_complete\":false") && !error.empty(), "the last status isn't 'recording', and the error is there: %s", status.c_str());
    check(r.is_folder_free(), "the replay folder is free");
    for (int i = 0; i < 20; i++) play_hour();
    Recording all = read_recording(r.replay);
    Verdict v = judge(all.sessions.at(0));
    check(count_wrong(all.sessions[0], v) == 0 && v.frames > 0, "nothing wrong is recorded in %zu frames", v.frames);
    check_game();
}

/* The unwind table of a whole program, the game's own if `HOI4_EXE` names it: which piece belongs to which function,
 * against a second reading of the table that is written differently. The file is mapped, never run. */
static void functions() {
    wchar_t path[MAX_PATH * 4];
    if (!GetEnvironmentVariableW(L"HOI4_EXE", path, ARRAYSIZE(path))) { printf("NOT RUN the pieces of the real game's functions: HOI4_EXE names no file\n"); return; }
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    auto base = (uint8_t *)((uintptr_t)LoadLibraryExW(path, nullptr, LOAD_LIBRARY_AS_IMAGE_RESOURCE) & ~(uintptr_t)3);
    check(base != nullptr, "the game's file is mapped");
    if (!base) return;
    auto headers = (IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    auto &where = headers->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_EXCEPTION];
    auto table = (RUNTIME_FUNCTION *)(base + where.VirtualAddress);
    size_t count = where.Size / sizeof *table;
    struct Piece { uint32_t first, begin, end; auto operator<=>(const Piece &) const = default; };
    std::map<uint32_t, uint32_t> parent;
    for (size_t i = 0; i < count; i++) {
        uint8_t *info = base + table[i].UnwindData;
        if (info[0] >> 3 & UNW_FLAG_CHAININFO) parent[table[i].BeginAddress] = *(uint32_t *)(info + 4 + 2 * ((info[2] + 1) & ~1));
    }
    std::vector<Piece> expected, found(count);
    std::map<uint32_t, int> pieces;
    size_t deepest = 0, split = 0;
    for (size_t i = 0; i < count; i++) {
        uint32_t first = table[i].BeginAddress;
        size_t depth = 0;
        for (auto up = parent.find(first); up != parent.end(); up = parent.find(first)) { first = up->second; depth++; }
        deepest = depth > deepest ? depth : deepest;
        expected.push_back({first, table[i].BeginAddress, table[i].EndAddress});
        split += ++pieces[first] == 2;
    }
    std::sort(expected.begin(), expected.end());
    auto list = (uint64_t (*)(const void *, Piece *, size_t))GetProcAddress(r.module, "core_functions");
    LARGE_INTEGER second, from, to;
    QueryPerformanceFrequency(&second);
    QueryPerformanceCounter(&from);
    uint64_t looked_up = list(base, found.data(), count);
    QueryPerformanceCounter(&to);
    check(count > 100000 && found == expected, "%zu pieces of %zu functions are told apart as by the second reading; %zu functions have several, up to %zu links away", count, pieces.size(), split, deepest);
    check(looked_up == count, "looked up one by one, the functions have %llu pieces; reading the table and looking all up took %lld ms", (unsigned long long)looked_up, (long long)((to.QuadPart - from.QuadPart) * 1000 / second.QuadPart));
    check(r.leave(), "called off, done and gone");
}

/* The process quits while a capture is under way, so its reader is gone and the gate still shut. Something that runs
 * after that calls a hooked function. It asks first whether the gate is open: a thread that waited there now would
 * wait for ever, and the process with it. */
static Recorder *quitting;
struct LateCall {
    bool armed = false;
    ~LateCall() {
        if (!armed) return;
        bool open = !quitting->look().gate;
        check(open, "a late call finds the gate open");
        if (open) quiet_hour();
        check(true, "and the process can end");
        printf("END of quit-reading\n");
    }
};
static thread_local LateCall late;
static void quit_reading() {
    static Recorder r(dll, folder);
    quitting = &r;
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) play_hour();
    r.settle();
    r.rehearse(AT_READ, WAIT, 1);
    quiet_hour();
    bool reading = wait_until([&] { return r.reached(AT_READ) != 0; }, 30000);
    Look l = r.look();
    check(reading && l.gate, "a capture is under way");
    if (!reading || !l.gate) printf("INFO reached %d gate %llu waiting %llu stopped %llu unread %llu admitted %llu, status %s\n", reading, l.gate, l.waiting, l.stopped, l.unread, l.admitted, r.status().c_str());
    late.armed = true;
    ExitProcess(failures != 0);
}

/* Another program is in the way: first it keeps the last status from being replaced, then it locks the place where the
 * recording goes on. */
static void blocked() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    HANDLE file = CreateFileW((r.session + L"\\status.json").c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
    check(r.leave(), "done and gone");
    CloseHandle(file);
    check(has(r.status(), "\"state\":\"recording\"") && has(r.file(L"bin\\collector.error.txt"), "the last status can't be written: Windows error"), "the error file says that the last status is missing: %s", r.file(L"bin\\collector.error.txt").c_str());
    check(r.attach(), "ready again");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    Sleep(50);
    file = CreateFileW((r.replay + L"\\proof.recording").c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
    OVERLAPPED at{};
    at.Offset = GetFileSize(file, nullptr);
    check(LockFileEx(file, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1 << 28, 0, &at) != 0, "another program locks the end of the recording");
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(2); }
    check(wait_until([&] { return r.has_stopped(); }, 3000), "the recording stops");
    check(r.wait_done() && r.wait_gone(), "the collector takes itself out");
    CloseHandle(file);
    check_left(r, "the recording can't be written: Windows error 33");
    Recording all = read_recording(r.replay);
    check(all.whole && all.sessions.size() == 2 && !all.sessions[1].ended && all.sessions[1].frames.size() == 10, "the recording is whole up to there");
    check_game();
}

/* The game quits with the hooks in place. */
static void quit() {
    Recorder r(dll, folder);
    Crowd crowd;
    Player player;
    check(r.attach(), "ready");
    player.play(20);
    ExitProcess(7);
}


/* In a new process: goes on with the recording that had no end. */
static void after_quit() {
    Recorder r(dll, folder, true);
    Recording before = read_recording(r.replay);
    uint64_t next = 0;
    for (auto &f : before.sessions.at(0).frames) for (auto &e : f.events) next = e.number + 1;
    check(before.sessions.size() == 1 && !before.sessions[0].ended && next > 0, "the last game's recording has %zu frames and no end", before.sessions[0].frames.size());
    check(r.attach(), "ready in a new process");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Recording all = read_recording(r.replay);
    check(all.whole && all.sessions.size() == 2 && all.sessions[0].frames.size() == before.sessions[0].frames.size(), "the new session stands behind the old frames");
    check(all.sessions.back().first_number == next, "event numbers go on behind the last one in the file (%llu)", next);
    check_session(all.sessions.back(), judge(all.sessions.back()), 0);
    check_game();
}

void measure(Recorder &r);

/* A crash says where, and ends the process at once. */
static LONG WINAPI crashed(EXCEPTION_POINTERS *what) {
    HMODULE module = nullptr;
    char name[MAX_PATH] = "no module";
    void *at = what->ExceptionRecord->ExceptionAddress;
    if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const wchar_t *)at, &module)) GetModuleFileNameA(module, name, sizeof name);
    printf("FAIL crashed with %lx at %p, %s+%llx\n", what->ExceptionRecord->ExceptionCode, at, name, (uint64_t)at - (uint64_t)module);
    TerminateProcess(GetCurrentProcess(), 125);
    return EXCEPTION_CONTINUE_SEARCH;
}

int wmain(int argc, wchar_t **argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    if (argc == 4 && !wcscmp(argv[1], L"inject")) return inject_from_outside((DWORD)_wtoi(argv[2]), argv[3]);
    if (argc < 4) return 2;
    SetUnhandledExceptionFilter(crashed);
    dll = argv[1];
    folder = argv[2];
    std::wstring what = argv[3];
    /* A hang is a failure, and must not stay behind. */
    std::thread([patience = argc > 4 ? _wtoi(argv[4]) : 300] { Sleep(patience * 1000); printf("FAIL it hangs\n"); ExitProcess(124); }).detach();
    for (auto &s : more_scenarios) if (what == s.name) { s.run(); printf("END of %ls\n", s.name); return failures != 0; }
    const Scenario all[] = {
        {L"play", play}, {L"held", held}, {L"unproved", unproved}, {L"passing", passing}, {L"parked", parked}, {L"ending", ending},
        {L"repeat", repeat}, {L"refuse", refuse}, {L"unreadable", unreadable}, {L"quit", quit}, {L"after-quit", after_quit},
        {L"trap-before", [] { trap(AT_BEFORE, "bounds", true); }},
        {L"trap-after", [] { trap(AT_AFTER, "strike: ", true); }},
        {L"trap-read", [] { trap(AT_READ, "reading an hour: ", true); }},
        {L"trap-held", [] { trap(AT_READ, "reading an hour: ", false); }},
        {L"trap-locked-read", [] { trap(AT_LOCKED_READ, "reading an hour: ", true); }},
        {L"trap-locked-hook", [] { trap(AT_LOCKED_HOOK, "rename: ", true); }},
        {L"trap-write", [] { trap(AT_WRITE, "writing the recording: ", true); }},
        {L"trap-written", [] { trap(AT_WRITTEN, "writing the recording: ", true); }},
        {L"measure", [] { Recorder r(dll, folder); measure(r); }},
        {L"trap-runtime", [] { trap(AT_RUNTIME, "the collector's own thread: ", true); }}, {L"trap-steps", trap_steps}, {L"trap-for-good", trap_for_good},
        {L"frame-memory", frame_memory}, {L"unnamed", unnamed}, {L"sleeper", sleeper}, {L"double-hour", double_hour}, {L"crowded", crowded}, {L"exit-inside", exit_inside}, {L"inside-update", inside_update},
        {L"poor", poor}, {L"poor-thread", poor_thread}, {L"part-written", part_written}, {L"poor-for-good", poor_for_good}, {L"functions", functions}, {L"quit-reading", quit_reading}, {L"blocked", blocked}, {L"ended", ended}, {L"straggler", [] { straggler(false); }}, {L"straggler-foreign", [] { straggler(true); }}, {L"within", within}, {L"cut", cut}, {L"overrun", overrun}, {L"standing", standing}, {L"lingering", lingering},
        {L"stale-throw", [] { stale(true); }}, {L"stale-trap", [] { stale(false); }},
        {L"trap-escaped", [] { escape(THROW, 3, true); }},
        {L"throw-1", [] { escape(THROW, 1, false); }}, {L"throw-2", [] { escape(THROW, 2, false); }}, {L"throw-3", [] { escape(THROW, 3, false); }},
        {L"raise-1", [] { escape(RAISE, 1, false); }}, {L"raise-3", [] { escape(RAISE, 3, false); }},
    };
    for (auto &s : all) if (what == s.name) { s.run(); printf("END of %ls\n", s.name); return failures != 0; }
    printf("FAIL there is no scenario %ls\n", argv[3]);
    return 2;
}
