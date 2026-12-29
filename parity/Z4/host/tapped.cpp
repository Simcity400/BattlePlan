#include "scenarios.h"

/// The collector comes while a thread of the game has lost its processor between two instructions that a tap replaces. That thread has to finish them as they were, and the tap comes behind it.
static void tap_standing() {
    static Fort own{};
    std::atomic<bool> stop{false};
    std::atomic<int64_t> calls{0};
    std::atomic<uint64_t> wrong{0};
    std::thread builder([&] {
        while (!stop) {
            int64_t wanted = own.level + 3;
            wrong += game_enter_build(&own, 3) != wanted || own.level != wanted || own.mirror != -wanted;
            calls++;
        }
    });
    const auto site = (DWORD64)GetProcAddress(GetModuleHandleW(nullptr), "game_build");
    HANDLE thread = builder.native_handle();
    // An interrupt never falls between these two instructions by itself, so a thread that was met right before or behind them takes the one step that brings it there: `mov rcx, [rbx + 8]` forward, `add rcx, rax` back.
    bool stands = wait_until([&] {
        SuspendThread(thread);
        CONTEXT at{};
        at.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
        if (GetThreadContext(thread, &at) && (at.Rip == site || at.Rip == site + 7)) {
            at.Rcx = at.Rip == site ? *(DWORD64 *)(at.Rbx + 8) : at.Rcx - at.Rax;
            at.Rip = site + 4;
            if (SetThreadContext(thread, &at)) return true;
        }
        ResumeThread(thread);
        return false;
    });
    check(stands, "a thread stands between two instructions that the tap replaces, after %lld calls", calls.load());
    if (!stands) { stop = true; builder.join(); return; }
    Recorder r(dll, folder);
    r.prepare({});
    r.inject();
    bool early = r.wait_ready(3000);
    check(original.same(BUILD), "as long as it stands there nobody touches that place; %s", early ? "all others are recorded meanwhile" : "the collector waits");
    stop = true;
    ResumeThread(thread);
    builder.join();
    check(wrong == 0 && own.level == 3 * calls, "it has finished the game's own instructions: %lld after %lld calls", own.level, calls.load());
    check(early || r.wait_ready(), "ready");
    check(wait_until([] { return !original.same(BUILD); }), "the tap is placed once the thread is through");
    for (int i = 0; i < 20; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

/// Somebody ends a thread by force while it is inside a hooked function, so nothing of it comes back and no thread-end callback runs. The game has to play on. It may cost the recording, but nobody may wait for that thread for good.
static void killed_inside() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    static std::atomic<bool> there{false};
    static const std::function<void()> waits = [] { there = true; Sleep(INFINITE); };
    std::thread victim([] { stock_does = &waits; game_set_stock(&game_world.countries[QUIET_ROW], 5000, 0); });
    check(wait_until([] { return there.load(); }), "a thread is inside a hooked function");
    TerminateThread(victim.native_handle(), 1);
    victim.join();
    ULONGLONG longest = 0, whole = 0;
    for (int i = 0; i < 30; i++) {
        ULONGLONG begun = microseconds();
        play_hour();
        longest = (std::max)(longest, microseconds() - begun);
        whole += microseconds() - begun;
    }
    check(longest < 1000000, "the game's own thread plays 30 hours behind it in %.1f ms, the longest %.1f ms", (double)whole / 1e3, (double)longest / 1e3);
    SetEvent(r.detach);
    bool done = r.wait_done(), gone = done && r.wait_gone(10000);
    std::string why = r.file(L"bin\\collector.error.txt"), stays = r.file(L"bin\\collector.resident.txt");
    printf("INFO done %d, gone %d; stays: %s; why: %s\n", done, gone, stays.c_str(), why.c_str());
    check(done, "whoever records hears that it is over");
    check(gone || !stays.empty(), "the DLL has left, or says why it stays");
    check(original.same(), "the game has its own code back");
    Recording all = read_recording(r.replay);
    size_t late = 0;
    const Session &s = all.sessions.at(0);
    size_t loaded = 0;
    for (auto &f : s.frames) { late += f.late || f.halfway; loaded += f.loaded; }
    printf("INFO %zu frames, %zu of them of a loaded world, %llu lost, %zu late or halfway, stopped %u, %zu holes\n", s.frames.size(), loaded, s.lost, late, s.stopped, judge(s).holes);
    check(all.whole && s.frames.size() - loaded + s.lost == 40, "each of the 40 hours is there or counted as lost");
    for (int i = 0; i < 5; i++) quiet_hour();
    check(true, "the game plays on without it");
}

const std::vector<Scenario> tapped_scenarios = {{L"tap-standing", tap_standing}, {L"killed-inside", killed_inside}};
