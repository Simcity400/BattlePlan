#include "scenarios.h"
#include <algorithm>
#include <compare>
#include <psapi.h>
#include <random>
#include <tlhelp32.h>

std::wstring dll, folder;
extern "C" uint8_t game_drill[], game_widen[], game_repair[], game_build[], game_full_house[], game_full_house_odd[], game_passage[], game_survey[], game_world_reset[], game_proclaim[], game_muster_daily[];
static const void *const places[HOOKS] = {(void *)game_set_stock, (void *)game_grant, (void *)game_levy, (void *)game_tribute, (void *)game_rename, (void *)game_strike, (void *)game_enroll, (void *)game_quote, (void *)game_forecast,
    game_drill, game_repair, game_build, (void *)game_raze, game_widen, game_full_house, game_full_house_odd, game_passage, game_survey, (void *)game_enlist, (void *)game_decree, game_proclaim, (void *)game_muster, game_muster_daily, (void *)game_settle,
    game_world_reset, (void *)game_world_delete, (void *)game_world_load, (void *)game_batch, (void *)game_hourly};
Code::Code() { for (uint32_t i = 0; i < HOOKS; i++) memcpy(bytes[i], places[i], 16); }
bool Code::same(uint32_t i) const { return !memcmp(bytes[i], places[i], 16); }
bool Code::same() const { for (uint32_t i = 0; i < HOOKS; i++) if (!same(i)) return false; return true; }
const Code original;
static const bool crosses = ((uintptr_t)game_drill & 0xfff) == 0xffd;
bool is_hooked() { return !original.same(HOURLY); }

void check_left(const Recorder &r, const char *error, const char *batches) {
    std::string status = r.status(), why = r.file(L"bin\\collector.error.txt");
    check(!GetModuleHandleW((r.bin + L"\\collector.dll").c_str()) && r.file(L"bin\\collector.resident.txt").empty(), "the DLL has left the game");
    check(original.same(), "the game has its own code back");
    bool closed = crosses;
    for (const void *place : places) { MEMORY_BASIC_INFORMATION page{}; closed &= VirtualQuery(place, &page, sizeof page) && page.Protect == PAGE_EXECUTE_READ; }
    check(closed, "each page of its code is closed again");
    check(has(status, "\"state\":\"detached\"") && has(status, (std::string("\"batch_publication\":\"") + batches + "\"").c_str()), "the last status says detached, and that batches were %s", batches);
    check(has(status, "\"is_open\":true") || (has_every_unit && has(status, "\"looks\":{\"count\":")), "the last status has what the reader said before it was closed");
    if (!error) check(why.empty() && has(status, "\"drain_complete\":true") && has(status, "\"error\":null"), "no error is reported%s%s", why.empty() ? "" : ": ", why.c_str());
    check(WaitForSingleObject(r.idle, 0) == WAIT_OBJECT_0, "the recorder's idle event is set");
    if (error) check(has(why, error) && has(status, "\"drain_complete\":false") && !has(status, "\"error\":null"), "the error is reported: %s", why.c_str());
}
void check_game() {
    check(truth.wrong == 0 && begun == cleaned, "the game got its own results from every call, and cleaned up after each of %lld", begun.load());
}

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
        check(s.hours + 1 >= played, "all %llu hours between ready and detach are accounted for, but for one that was under way", played);
        check(s.first_number == next, "event numbers go on where the file ended (%llu)", next);
        check(v.held * 2 < v.frames, "the game went on beside most captures: %zu of %zu", v.frames - v.held, v.frames);
        next = s.next_number;
    }
    crowd.end();
    player.end();
    check_game();
}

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
        check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture holds the game");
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

static void unproved() {
    Recorder r(dll, folder);
    truth.ends_with_update = true;
    std::atomic<bool> inside{false}, release{false};
    std::thread sitter([&] { Commands sit{[&] { inside = true; while (!release) Sleep(1); }, 1}; play_batch(&sit); });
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

static void trap(Place place, const char *error, bool reader, What what = TRAP) {
    Recorder r(dll, folder);
    Recorder::Lies lies;
    if (!reader) { lies.fault = "acquisition"; lies.ordinal = 2; }
    int32_t last_good;
    uint64_t hooked;
    {
        Crowd crowd(2);
        Player player;
        check(r.attach(lies) && r.reads(), "ready");
        player.play(60);
        r.rehearse(place, what, 1);
        bool stopped = wait_until([&] { return r.has_stopped(); }, 60000);
        check(stopped, what == ALWAYS ? "a trap in each hour stops the recording" : "the trap stops the recording");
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
    check(all.whole && v.frames >= 10 && s.frames.back().hour <= last_good, "the recording is whole and ends with the last good hour");
    if (v.frames < 50) {
        std::string status = r.status();
        size_t at = status.find("\"captures_refused\":");
        printf("NOTE only %zu hours were recorded before it; %s\n", v.frames, at == std::string::npos ? "" : status.substr(at, 28).c_str());
    }
    check_session(s, v, 1);
    check(s.lost + 1 >= hooked, "all %llu hours that passed until the hooks were gone are among the %llu lost ones", hooked, s.lost);
    check_game();
}

enum Cost { AN_HOUR, HAS_EVENTS, KEPT };
static void outlives(Place place, bool reader, Cost cost = AN_HOUR) {
    enum { TRAPS = 2, WHOLE = 5 };
    Recorder r(dll, folder);
    Recorder::Lies lies;
    if (!reader) { lies.fault = "acquisition"; lies.ordinal = 2; }
    {
        Crowd crowd(2);
        Player player;
        check(r.attach(lies) && r.reads(), "ready");
        player.play(60);
        for (int i = 0; i < TRAPS; i++) {
            if (r.has_stopped()) {
                r.wait_done();
                check(false, "the recording goes on: %s, %s", r.file(L"bin\\collector.error.txt").c_str(), r.file(L"progress").substr(0, 4000).c_str());
                return;
            }
            r.rehearse(place, TRAP, 1);
            check(wait_until([&] { return r.reached(place) != 0; }), "it traps");
            check(player.play(40), "the game plays on");
        }
        player.end();
        check(player.raised == 0, "the game's thread kept its priority");
    }
    r.settle();
    int32_t first = game_world.hour + 1;
    for (int i = 0; i < WHOLE; i++) { quiet_hour(); r.settle(); }
    check(!r.has_stopped(), "the recording goes on: %s", r.has_stopped() ? r.file(L"bin\\collector.error.txt").c_str() : "without an error");
    r.settle_status(); r.settle_status();
    std::string status = r.status(), progress = r.file(L"progress");
    check(has(status, "\"error\":null") && has(status, "\"worker_panic\":\"reading an hour panicked: trap") && has(status, "\"readings_broken\":2"), "the status counts both and names the first: %s", status.substr(0, 600).c_str());
    check(has(progress, "worker_panic reading an hour panicked: trap") && has(progress, "reading_broken: the hour is lost"), "and so do the steps");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Recording all = read_recording(r.replay);
    Session s = all.sessions.at(0);
    Verdict v = judge(s, true);
    check(all.whole && all.sessions.size() == 1 && v.lost == s.lost && (cost == KEPT || s.lost >= TRAPS), "one run, and each hour that it lacks is named: %llu lost, %llu named", s.lost, v.lost);
    if (cost == HAS_EVENTS) check(v.skipped >= 1, "what it trapped on is told to nobody again: %zu times the events go on further up", v.skipped);
    size_t whole = 0;
    for (auto &f : s.frames) whole += f.hour >= first && !f.lost_before;
    check(whole == WHOLE, "the hours behind them are there: %zu", whole);
    check_session(s, v, 0);
    check_game();
}

void family_goes(const char *family, const char *cause, const std::function<void(const Recorder &)> &traps, const std::vector<uint32_t> &silent) {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    int32_t last = game_world.hour;
    traps(r);
    quiet_hour();
    wait_until([&] { return !r.look().unread || r.has_stopped(); }, 30000);
    if (!r.has_stopped()) {
        { Crowd crowd(2); for (int i = 0; i < 150; i++) play_hour(); }
        r.settle();
        set_stock(QUIET_ROW, 5000, 0);
        for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    }
    check(!r.has_stopped(), "a callback of the family %s traps, and the recording goes on without it", family);
    r.settle_status();
    r.settle_status();
    std::string status = r.status(), progress = r.file(L"progress");
    size_t named = status.find(std::string("{\"family\":\"") + family + "\","), told = named == std::string::npos ? named : status.find("\"stage\":\"callback\",\"cause\":\"" + std::string(cause), named);
    check(told != std::string::npos && status.find('}', named) > told && has(status, "\"state\":\"recording\"") && has(status, "\"error\":null"), "the status names the family with the reason, and no error: %s", named == std::string::npos ? status.c_str() : status.substr(named, 200).c_str());
    check(has(progress, (std::string(" hook family ") + family + " withdrawn: " + cause).c_str()), "so do the steps");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn == 0, "no value is torn in %zu frames of %u rows", v.frames, ROWS);
    check(v.stale + v.newer == 0, "no value is older than its hour, and none newer: %zu and %zu are", v.stale, v.newer);
    check(v.numbers + v.broken_hours + v.pictures == 0 && s.ended && s.stopped == 0 && s.hours == v.frames + s.lost && s.lost * 20 <= s.hours && !s.frames.empty() && s.frames.back().hour == game_world.hour,
        "each of %llu hours to the last one is a frame or counted as lost (%llu)", s.hours, s.lost);
    size_t late = 0, others = 0;
    auto is_silent = [&](const Event &e) { return std::find(silent.begin(), silent.end(), e.hook) != silent.end(); };
    for (auto &f : s.frames) {
        for (auto &e : f.events) if (f.hour > last + 1) (is_silent(e) ? late : others)++;
        std::erase_if(f.events, is_silent);
    }
    for (auto &[hour, h] : truth.hours) {
        if (std::find(silent.begin(), silent.end(), STRIKE) != silent.end()) std::fill(h.strikes.begin(), h.strikes.end(), 0);
        if (std::find(silent.begin(), silent.end(), DECREE) != silent.end()) std::fill(h.decrees.begin(), h.decrees.end(), 0);
    }
    check(late == 0 && others > 300 && judge(s).holes == 0, "the family tells nothing more (%zu), and no call of the others is missing among %zu events", late, others);
    check_game();
}
static void trap_before() { family_goes("stocks", "set_stock: ", [](const Recorder &r) { r.rehearse(AT_BEFORE, TRAP, 1); set_stock(3, 1, 0); }, {}); }
static void trap_after() { family_goes("strikes", "strike: ", [](const Recorder &r) { r.rehearse(AT_AFTER, TRAP, 1); strike(0, truth.struck[0] + 1); }, {STRIKE}); }
static void storm() {
    size_t wrong = 0, gone = 0, frames = 0;
    uint64_t lost = 0;
    constexpr size_t rounds = 4;
    for (size_t round = 0; round < rounds; round++) {
        Recorder r(dll, folder);
        truth.hours.clear();
        check(r.attach() && r.reads(), "ready");
        for (int i = 0; i < 6; i++) { play_hour(); r.settle(); }
        {
            Crowd crowd(4);
            for (int i = 0; i < 5; i++) play_hour();
            r.rehearse(AT_BEFORE, TRAP, 1); r.rehearse(AT_AFTER, TRAP, 1); r.rehearse(AT_LOCKED_HOOK, TRAP, 1);
            for (int i = 0; i < 150; i++) play_hour();
        }
        r.settle();
        for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
        std::string progress = r.file(L"progress");
        size_t lines = 0;
        for (size_t at = 0; (at = progress.find(" withdrawn: ", at)) != std::string::npos; at++) lines++;
        gone += lines != 0;
        bool stopped = r.has_stopped(), left = r.leave();
        Session s = read_recording(r.replay).sessions.at(0);
        Verdict v = judge(s);
        bool right = !stopped && left && v.torn + v.stale + v.newer + v.broken_hours + v.numbers + v.pictures == 0 && s.hours == v.frames + s.lost && !s.frames.empty() && s.frames.back().hour == game_world.hour;
        if (!right) printf("INFO round %zu: stopped %d left %d, %llu hours, %zu frames, %llu lost, torn %zu stale %zu newer %zu broken %zu numbers %zu pictures %zu\n", round, stopped, left, s.hours, v.frames, s.lost, v.torn, v.stale, v.newer, v.broken_hours, v.numbers, v.pictures);
        wrong += !right;
        frames += v.frames;
        lost += s.lost;
    }
    check(gone == rounds, "in each of %zu rounds families trap at once and go", rounds);
    check(wrong == 0 && frames > rounds * 150, "each recording goes on to the last hour, and none of %zu frames is wrong, though %llu hours are lost by count", frames, lost);
    check_game();
}
static void trap_locked_hook() {
    family_goes("names", "rename: ", [](const Recorder &r) {
        char name[] = "9/1 lost";
        r.rehearse(AT_LOCKED_HOOK, TRAP, 1);
        game_rename(&game_world.countries[4], name, sizeof name - 1);
    }, {RENAME});
}

static const char *const OWN_THREAD = "the collector's own thread: trap";
void quiet_hour(const std::function<void()> &work) {
    Commands nothing{[] {}, 0};
    Commands batch{[&] { game_hourly(&game_world, &nothing); work(); note_hour(); }, 1};
    play_batch(&batch);
}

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
        told &= r.wait_done(60000);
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
    check(told && steps >= FAMILIES + TURNS, "after a trap in any of the thread's %lld steps `done` comes, and the last status and the error file name the trap", (long long)steps);
    check(out, "each time the game has its own code back, the DLL is gone and the replay folder is free");
    check(right && recorded > 0, "each time the recording is right, and has its end if it had begun: %zu hours in all", recorded);
    check(again && steps < 99, "the next session, without a trap, ends without an error");
    check_game();
}

static void trap_for_good() {
    Recorder r(dll, folder);
    Crowd crowd(2);
    Player player;
    check(r.attach() && r.reads(), "ready");
    player.play(30);
    wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() >= 25; }, 30000);
    std::atomic<bool> go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
    while (!there) Sleep(1);
    player.play(5);
    r.rehearse(AT_RUNTIME, ALWAYS, 0);
    check(r.wait_done(), "`done` comes, without being called off");
    go = true;
    slow.join();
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
    bool counted = id && counts && sscanf(id, "\"session\":%llu", &session) == 1 && sscanf(counts, "\"hours\":%llu,\"dropped_frames\":%llu", &hours, &lost) == 2;
    check(counted && session == all.sessions[0].id && hours == v.frames && lost > 0, "it says how many hours are recorded (%llu), and how many are not (%llu)", hours, lost);
    check_game();
}

static void escape(Mood mood, int depth, bool trapping) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 20; i++) play_hour();
    if (trapping) r.rehearse(AT_ESCAPED, TRAP, 1);
    Look before = r.look();
    int64_t written = game_world.countries[5].stock;
    Caught caught;
    auto write = [&] { stock_mood = mood; game_set_stock(&game_world.countries[5], 1000, 0); };
    Commands update{[&] { if (depth == 1) catching(caught, write); else write(); }, 0};
    auto hour = [&] { game_hourly(&game_world, &update); };
    Commands commands{[&] { if (depth == 2) catching(caught, hour); else hour(); }, 1};
    catching(caught, [&] { play_batch(&commands); });
    check(caught.refused == (mood == THROW) && caught.raised == (mood == RAISE), "the game caught its own exception, once, %d hooks further up", depth);
    check(caught.lost == 0, "behind the catch the game's registers hold what they held before it, rbx to r15 and xmm6 to 15 (%d of 28 words lost)", caught.lost);
    check(game_world.countries[5].stock == written + 1000, "the value had changed before the throw");
    Look after = r.look();
    check(before.inside == 0 && after.inside == 0, "the thread is in no hook any more, so its next batch counts as the outermost");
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
    check(!second.wait_ready(60000) && has(second.file(L"bin\\collector.error.txt"), "another collector already runs in this game") && second.wait_gone(), "a second collector is refused and leaves");
    for (int i = 0; i < 20; i++) play_hour();
    check(truth.wrong == 0 && begun == cleaned, "the game got its own results, and cleaned up after each of %lld calls", begun.load());
}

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
    check(r.look().reader_priority == THREAD_PRIORITY_HIGHEST, "because they wait, the reader goes before them");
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

static void ended() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    std::thread([] { try { stock_mood = THROW; game_set_stock(&game_world.countries[1], 1, 0); } catch (const Refused &) {} }).join();
    check(r.wait_done() && r.wait_gone(), "the thread of the exception is gone, so the DLL can go too");
    check_left(r, "threw an exception through it");
    check_game();
}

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
    if (throws) check(s.stopped != 0, "the recording stopped there");
    else check(s.stopped == 0 && s.lost == 0 && s.frames.back().hour == game_world.hour, "the recording went on, with every hour");
}

static __declspec(noinline) void sleep_over_old_words();
static void straggler(bool foreign) {
    Recorder r(dll, folder);
    std::atomic<bool> go{false}, there{false};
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
    check(v.newer == 0 && v.late >= 1, "the hour that ended before anybody could read says that later values may be in it: %zu do, and %zu values are newer without a word", v.late, v.newer);
    check(has(r.status(), "\"batch_publication\":\"proven\""), "every batch is seen, so captures go on beside the game");
    check(!s.frames.empty() && s.frames[0].hour >= out && s.frames[0].lost_before == (uint64_t)(s.frames[0].hour - first), "the hours until then are lost by count: the first frame has %llu before it", s.frames.empty() ? 0 : s.frames[0].lost_before);
    check(v.broken_hours + v.holes + v.numbers == 0 && s.hours == v.frames + s.lost, "each of %llu hours is a frame or counted as lost (%llu)", s.hours, s.lost);
    check_game();
}

static std::atomic<int> asleep;
static std::atomic<bool> awake;
static __declspec(noinline) void sleep_over_old_words() {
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

static void frame_memory() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.rehearse(AT_FRAME, TRAP, 1);
    quiet_hour([] { set_stock(QUIET_ROW, 5000, 0); strike(0, truth.struck[0] + 1); });
    check(wait_until([&] { return r.reached(AT_FRAME) != 0; }), "the frame with the change found no memory");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.stale == 0, "the next frame has what the lost one held: %zu old values in %zu frames", v.stale, v.frames);
    check(v.holes + v.numbers == 0 && v.events > 20, "and the events that it held: %zu are missing of %zu", v.holes + v.numbers, v.events);
    check(s.lost >= 1 && s.stopped == 0 && v.torn + v.broken_hours == 0 && s.hours == v.frames + s.lost, "its hour is counted as lost: %llu of %llu", s.lost, s.hours);
    check_game();
}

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

static void within() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    Commands nothing{[] {}, 0};
    std::function<void()> update = [&] { game_hourly(&game_world, &nothing); note_hour(); };
    r.settle();
    update();
    stock_does = &update;
    set_stock(QUIET_ROW, 5000, 0);
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t half_done = 0;
    for (auto &f : s.frames) half_done += f.halfway;
    check(v.torn == 0, "the half-done change stands in no hour that doesn't say so: %zu frames, %llu hours lost", v.frames, s.lost);
    check(s.lost == 0 && half_done == 1, "an update that comes from the middle of a writer loses no hour, and that one alone says that it was read there: %llu lost, %zu", s.lost, half_done);
    check_session(s, v, 0);
    check_game();
}

void until_read(const Recorder &r) {
    Commands nothing{[] {}, 0};
    wait_until([&] { if (r.look().unread) { game_batch(&nothing); Sleep(10); } return !r.look().unread; }, 30000);
}
static void overrun() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    until_read(r);
    std::atomic<bool> go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 5, 0); });
    while (!there) Sleep(1);
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    play_batch(&update);
    Sleep(50);
    SetEvent(r.detach);
    check(!wait_until([&] { return has(r.file(L"progress"), " final_hour_read "); }, 500) && is_hooked(), "a slow writer keeps the last hour from being read, and the hourly hook stays until it is");
    game_world.hour++;
    go = true;
    slow.join();
    check(r.wait_done() && r.wait_gone(), "called off, done and gone");
    game_world.hour--;
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.broken_hours == 0 && s.lost == 1, "the hour that was written over is lost, not mistaken for the next: %zu frames, %llu lost", v.frames, s.lost);
    check_session(s, v, 0);
    check_game();
}

static void hour_pending() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    quiet_hour();
    r.settle();
    auto pending = (const std::atomic<uint32_t> *)GetProcAddress(r.module, "core_hour_waits");
    r.rehearse(AT_GATE, WAIT, 1);
    quiet_hour();
    bool shut = wait_until([&] { return r.reached(AT_GATE) != 0; });
    check(shut, "the reader has shut the gate");
    check(pending != nullptr, "the test DLL exposes the pending hour");
    if (shut && pending) check(pending->load() != 0, "the hour stays pending until the writers are out");
    r.rehearse(AT_GATE, NOTHING, 0);
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}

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
        std::thread([] { set_stock(3, 1, 0); }).join();
        wait_until([&] { return !r.look().gate; });
        std::thread other([&] { Commands sit{[&] { sits = true; while (!leave) YieldProcessor(); }, 1}; play_batch(&sit); });
        while (!sits) Sleep(1);
        go = true;
        slow.join();
        Commands nothing{[] {}, 0};
        Commands next{[&] {
            r.rehearse(AT_GATE, WAIT, 1);
            leave = true;
            wait_until([&] { return r.reached(AT_GATE) != 0; }, 30000);
            std::thread lets_go([&] { wait_until([&] { return r.look().waiting != 0; }, 30000); r.rehearse(AT_GATE, NOTHING, 0); });
            game_hourly(&game_world, &nothing);
            lets_go.join();
            note_hour();
        }, 1};
        play_batch(&next);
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
    check(missing == 0 && s.lost == 0, "an hour that others kept from being read is read before the next one is written over it: %zu are missing, %llu are counted as lost", missing, s.lost);
    check(v.torn + v.stale + v.newer + v.holes + v.numbers + v.broken_hours == 0 && s.stopped == 0 && s.hours == v.frames + s.lost, "the %zu frames are right, and each says how many hours are lost before it", v.frames);
    check_game();
}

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
                Commands outer{[&] { set_stock(dice() % QUIET_ROW, 1, 50); if (dice() % 4 == 0) play_batch(&inner); pause(20000); set_stock(dice() % QUIET_ROW, 1, 50); }, 5};
                play_batch(&outer);
                pause(3000);
            }
        });
        left &= r.reads();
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
        size_t bad = v.torn + v.stale + v.newer + v.holes + v.numbers + v.broken_hours + (s.hours != v.frames + s.lost);
        if (bad) printf("INFO round %d: torn %zu stale %zu newer %zu holes %zu numbers %zu hours %zu, %llu hours, %zu frames, %llu lost\n", round, v.torn, v.stale, v.newer, v.holes, v.numbers, v.broken_hours, s.hours, v.frames, s.lost);
        wrong += bad;
    }
    check(left, "8 times ready, with batches proven, done and gone");
    check(wrong == 0 && frames > 20, "with four threads in batches at once, %zu frames are right and %llu hours are counted as lost", frames, lost);
    check_game();
}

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
    WaitForSingleObject(thread, 60000);
    CloseHandle(thread);
    for (int i = 0; i < 5; i++) quiet_hour();
    check(wait_until([&] { return r.has_stopped(); }, 60000), "the recording stops");
    check(r.leave(), "done and gone");
    check_left(r, "its thread ended in the middle of it");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 2);
    check(truth.wrong == 0, "the game got its own results from every other call");
}

static void inside_update() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    std::atomic<bool> inside{false}, go{false};
    std::thread thread([&] {
        Commands waits{[&] { inside = true; while (!go) Sleep(1); }, 0};
        Commands batch{[&] { game_hourly(&game_world, &waits); note_hour(); }, 1};
        play_batch(&batch);
    });
    while (!inside) Sleep(1);
    SetEvent(r.detach);
    check(!wait_until([&] { return has(r.file(L"progress"), " final_hour_read "); }, 3000), "the end waits for the hour that the game is in, however long that takes");
    go = true;
    thread.join();
    check(r.wait_done() && r.wait_gone(), "called off in the middle of an update, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 11 && s.lost == 0, "that hour is recorded like the others: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    std::string progress = r.file(L"progress");
    check(has(progress, " final_hour_read 1\n") && !has(progress, " unread_hours_lost"), "the steps say so too");
    check_session(s, judge(s), 0);
    check_game();
}

static void hangs_writing() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    HANDLE go = CreateEventW(nullptr, TRUE, FALSE, nullptr), there = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::function<void()> wait = [&] { SetEvent(there); WaitForSingleObject(go, INFINITE); };
    std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 5, 0); });
    WaitForSingleObject(there, INFINITE);
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    play_batch(&update);
    strike(0, truth.struck[0] + 1);
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " final_hour_read 1\n"); }, 10000), "the last hour is read past somebody who hangs while he writes");
    SetEvent(go);
    slow.join();
    check(r.wait_done() && r.wait_gone(), "once it goes on, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 11 && s.lost == 0 && s.frames.back().halfway, "and that hour is recorded too, and says that it was read there: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    CloseHandle(go);
    CloseHandle(there);
    check_game();
}
static void last_overtaken() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_GATE, WAIT, 1);
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    play_batch(&update);
    check(wait_until([&] { return r.reached(AT_GATE) != 0; }), "the reader stands at the last hour and gets no further");
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " last_hour_awaited "); }, 5000), "the end waits for it");
    for (int i = 0; i < 3; i++) play_batch(&update);
    r.rehearse(AT_GATE, NOTHING, 0);
    check(r.wait_done() && r.wait_gone(), "the game went on without the reader, done and gone");
    check(has(r.file(L"progress"), " final_hour_read 0\n"), "the steps say that the last hour wasn't read");
    check(!has(r.file(L"progress"), " last_hour_given_up"), "and nobody tried to read it in a later world");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 10 && s.lost == 1, "an hour that the game has left is lost, and no later one stands in its place: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    check_session(s, judge(s), 0);
    check_game();
}
static void last_owed() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_GATE, WAIT, 1);
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    play_batch(&update);
    check(wait_until([&] { return r.reached(AT_GATE) != 0; }), "the reader stands at the last hour and gets no further");
    SetEvent(r.detach);
    strike(0, truth.struck[0] + 1);
    r.rehearse(AT_GATE, NOTHING, 0);
    check(r.wait_done() && r.wait_gone(), "the game went on without the reader and then stood still, done and gone");
    check(has(r.file(L"progress"), " final_hour_read 1\n"), "the steps say that the last hour was read");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 11 && s.lost == 0, "the last hour is recorded at the second try: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    check_session(s, judge(s), 0);
    check_game();
}
static void last_alone(bool proven, bool is_bare) {
    Recorder r(dll, folder);
    truth.ends_with_update = !proven;
    std::atomic<bool> inside{false}, release{false}, go{false}, there{false};
    std::thread sitter([&] { if (proven) return; Commands sit{[&] { inside = true; while (!release) Sleep(1); }, 1}; play_batch(&sit); });
    while (!proven && !inside) Sleep(1);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    release = true;
    sitter.join();
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { if (is_bare) return; stock_does = &wait; set_stock(QUIET_ROW, 5, 0); });
    while (!is_bare && !there) Sleep(1);
    if (is_bare) { game_hourly(&game_world, &nothing); note_hour(); } else play_batch(&update);
    if (!is_bare) strike(0, truth.struck[0] + 1);
    SetEvent(r.detach);
    Sleep(1500);
    go = true;
    slow.join();
    ULONGLONG since = GetTickCount64();
    check(r.wait_done() && r.wait_gone() && GetTickCount64() - since < 20000, "the game does nothing more, and still the end comes");
    if (!is_bare) check(!has(r.status(), "\"captures_refused\":0,"), "the reader had tried and was refused");
    Session s = read_recording(r.replay).sessions.at(0);
    if (proven) check(s.hours == 11 && s.frames.size() == 11 && s.lost == 0, "the last hour is recorded like the others: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    else check(s.hours == 11 && s.lost == 1 && has(r.file(L"progress"), " last_hour_given_up"), "nobody can read that hour, so it is counted as lost, and the steps say so: %llu hours, %llu lost", s.hours, s.lost);
    check_session(s, judge(s), 0);
    check_game();
}
static void hangs_inside(bool has_ended) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    HANDLE go = CreateEventW(nullptr, TRUE, FALSE, nullptr), inside = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::function<void()> hangs = [&] { SetEvent(inside); WaitForSingleObject(go, INFINITE); };
    std::thread thread([&] {
        Commands waits{[&] { if (!has_ended) hangs(); }, 0};
        Commands batch{[&] { game_hourly(&game_world, &waits); note_hour(); if (has_ended) hangs(); }, 1};
        play_batch(&batch);
    });
    WaitForSingleObject(inside, INFINITE);
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " last_hour_awaited "); }, 5000), "the end says that it waits for an hour");
    size_t length = r.file(L"progress").size();
    Sleep(22000);
    check(r.file(L"progress").size() == length, "a game that hangs in its hour gives no sign of life");
    check(wait_until([&] { return has(r.file(L"progress"), " final_hour_read 0\n"); }, 20000) && has(r.file(L"progress"), " last_hour_given_up: the game stands still"), "after half a minute without any work that hour is given up by name");
    if (has_ended) check(r.wait_done() && r.is_folder_free() && has(r.status(), "\"drain_complete\":true"), "whoever records hears that it is over while the game still hangs");
    else wait_until([&] { return has(r.file(L"progress"), " acquisitions_quiet\n"); });
    SetEvent(go);
    thread.join();
    check(has_ended || (r.wait_done() && r.wait_gone()), "done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 10 && s.lost == 1, "the recording is finished with all hours before it: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    check_session(s, judge(s), 0);
    CloseHandle(go);
    CloseHandle(inside);
    check_game();
}
static void hangs_in_ours() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_BEFORE, WAIT, 1);
    std::thread slow([] { set_stock(QUIET_ROW, 5, 0); });
    check(wait_until([&] { return r.reached(AT_BEFORE) != 0; }), "a thread of the game stands in a callback of ours");
    SuspendThread(slow.native_handle());
    Commands nothing{[] {}, 0};
    Commands update{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
    play_batch(&update);
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " final_hour_read "); }, 30000), "nobody can pass by it, and still the end comes");
    wait_until([&] { return has(r.file(L"progress"), " acquisitions_quiet\n"); });
    r.rehearse(AT_BEFORE, NOTHING, 0);
    ResumeThread(slow.native_handle());
    slow.join();
    check(r.wait_done() && r.wait_gone(), "done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() + s.lost == 11, "the recording is finished, and that hour is in it or counted as lost: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    check_game();
}
static void stopped_inside() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    auto stopped = (std::atomic<uint32_t> *)GetProcAddress(r.module, "core_stopped");
    std::atomic<bool> inside{false}, go{false};
    std::thread thread([&] {
        Commands waits{[&] { inside = true; while (!go) Sleep(1); }, 0};
        Commands batch{[&] { game_hourly(&game_world, &waits); note_hour(); }, 1};
        play_batch(&batch);
    });
    while (!inside) Sleep(1);
    stopped->store(3);
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " final_hour_read 0\n"); }, 3000), "a recording that has stopped waits for no hour");
    wait_until([&] { return has(r.file(L"progress"), " acquisitions_quiet\n"); });
    go = true;
    thread.join();
    check(r.wait_done() && r.wait_gone(), "done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == s.frames.size() + 1 && s.lost == 1, "that hour is counted, and lost: %zu frames, %llu hours", s.frames.size(), s.hours);
    check_game();
}
static void inside_midnight() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    std::atomic<bool> inside{false}, go{false};
    std::thread thread([&] {
        Commands nothing{[] {}, 0};
        Commands batch{[&] { game_hourly(&game_world, &nothing); note_hour(); inside = true; while (!go) Sleep(1); }, 1};
        play_batch(&batch);
    });
    while (!inside) Sleep(1);
    SetEvent(r.detach);
    check(!wait_until([&] { return has(r.file(L"progress"), " final_hour_read "); }, 3000), "the hour has ended, and the end waits until the game is through with what it does behind it");
    check(has(r.file(L"progress"), " last_hour_awaited "), "and says so");
    std::atomic<bool> over{false};
    std::thread races([&] {
        thread.join();
        Commands nothing{[] {}, 0};
        Commands next{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
        while (!over) play_batch(&next);
    });
    go = true;
    bool is_gone = r.wait_done() && r.wait_gone();
    over = true;
    races.join();
    check(is_gone, "called off behind the last hour while the game races on, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 11 && s.frames.size() == 11 && s.lost == 0, "the last hour is recorded like the others: %zu frames, %llu hours, %llu lost", s.frames.size(), s.hours, s.lost);
    check_session(s, judge(s), 0);
    check_game();
}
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

static void standing() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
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

static void slow_writer() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) play_hour();
    r.settle();
    for (bool somebody_comes : {false, true}) {
        std::atomic<bool> go{false}, there{false}, through{false};
        std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
        std::thread writer([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
        while (!there) Sleep(1);
        Commands nothing{[] {}, 0};
        Commands batch{[&] { game_hourly(&game_world, &nothing); note_hour(); }, 1};
        uint64_t refused_before = strtoull(strstr(r.status().c_str(), "\"captures_refused\":") + 19, nullptr, 10);
        play_batch(&batch);
        Sleep(100);
        check(r.look().gate != 0, "a capture waits for a writer that is under way, while nobody else wants anything");
        std::thread other;
        if (somebody_comes) {
            other = std::thread([&] { set_stock(3, 1, 0); through = true; });
            check(wait_until([&] { return through.load(); }, 5000) && !go, "somebody comes to the gate, and the capture gives up at once, for a later one");
        }
        go = true;
        writer.join();
        if (other.joinable()) other.join();
        if (somebody_comes) quiet_hour();
        r.settle();
        r.settle_status();
        r.settle_status();
        uint64_t refused = strtoull(strstr(r.status().c_str(), "\"captures_refused\":") + 19, nullptr, 10) - refused_before;
        check(somebody_comes ? refused > 0 : refused == 0, "%s: %llu captures gave up", somebody_comes ? "that is counted" : "a writer that is under way gets the time it needs", refused);
    }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

static void leaves_behind() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    HANDLE thread = CreateThread(nullptr, 0, (LPTHREAD_START_ROUTINE)(void *)r.look_at, malloc(sizeof(Look)), CREATE_SUSPENDED, nullptr);
    SetEvent(r.detach);
    bool saved = r.wait_saved();
    check(saved && !r.has_left() && GetModuleHandleW((r.bin + L"\\collector.dll").c_str()), "the recorder goes on while a thread still keeps the DLL in the game");
    std::string status = r.status();
    check(has(status, "\"state\":\"detached\"") && has(status, "\"drain_complete\":true") && r.is_folder_free(), "by then the last status is there, and the recordings are free: %s", status.c_str());
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    ResumeThread(thread);
    check(WaitForSingleObject(thread, 60000) == WAIT_OBJECT_0 && r.wait_gone(), "that thread finds its code still there, and then the DLL goes");
    CloseHandle(thread);
    check_left(r, nullptr);
    check_game();
}
static void lingering() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    HANDLE thread = CreateThread(nullptr, 0, (LPTHREAD_START_ROUTINE)(void *)r.look_at, malloc(sizeof(Look)), CREATE_SUSPENDED, nullptr);
    SetEvent(r.detach);
    bool done = r.wait_done();
    std::string resident = r.file(L"bin\\collector.resident.txt");
    check(done && has(resident, "threads of the collector are still running"), "done, but it stays: %s", resident.c_str());
    ResumeThread(thread);
    check(WaitForSingleObject(thread, 60000) == WAIT_OBJECT_0, "that thread finds its code still there");
    CloseHandle(thread);
    check_game();
}

struct Holding { size_t outside; long long blocks; };
template <typename Each> static void each_heap_entry(Each each) {
    HANDLE heaps[64];
    for (DWORD i = 0, n = GetProcessHeaps(ARRAYSIZE(heaps), heaps); i < n && i < ARRAYSIZE(heaps); i++) {
        PROCESS_HEAP_ENTRY entry{};
        HeapLock(heaps[i]);
        while (HeapWalk(heaps[i], &entry)) each(entry);
        HeapUnlock(heaps[i]);
    }
}
static Holding holding() {
    Holding all{};
    each_heap_entry([&](const PROCESS_HEAP_ENTRY &entry) { all.blocks += (entry.wFlags & PROCESS_HEAP_ENTRY_BUSY) != 0; });
    std::map<uintptr_t, size_t> pieces;
    MEMORY_BASIC_INFORMATION part{};
    for (uintptr_t at = 0; VirtualQuery((void *)at, &part, sizeof part); at = (uintptr_t)part.BaseAddress + part.RegionSize)
        if (part.State == MEM_COMMIT && part.Type == MEM_PRIVATE) pieces[(uintptr_t)part.AllocationBase] += part.RegionSize;
    each_heap_entry([&](const PROCESS_HEAP_ENTRY &entry) {
        if (!VirtualQuery(entry.lpData, &part, sizeof part)) return;
        if (auto piece = pieces.find((uintptr_t)part.AllocationBase); piece != pieces.end()) piece->second = 0;
    });
    for (auto &[at, bytes] : pieces) all.outside += bytes;
    return all;
}
static DWORD heap_count() { HANDLE heaps[64]; return GetProcessHeaps(ARRAYSIZE(heaps), heaps); }
static DWORD handles() { DWORD n = 0; GetProcessHandleCount(GetCurrentProcess(), &n); return n; }
int stray_threads() {
    static const auto next = (LONG(NTAPI *)(HANDLE, HANDLE, ACCESS_MASK, ULONG, ULONG, HANDLE *))GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtGetNextThread");
    static const auto ask = (LONG(NTAPI *)(HANDLE, int, void *, ULONG, ULONG *))GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationThread");
    int stray = 0;
    HANDLE at = nullptr;
    for (HANDLE then; next(GetCurrentProcess(), at, THREAD_QUERY_INFORMATION | SYNCHRONIZE, 0, 0, &then) >= 0; at = then) {
        if (at) CloseHandle(at);
        void *start = nullptr;
        HMODULE owner = nullptr;
        if (WaitForSingleObject(then, 0) == WAIT_OBJECT_0 || ask(then, 9, &start, sizeof start, nullptr) < 0) continue;
        stray += !GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const wchar_t *)start, &owner);
    }
    if (at) CloseHandle(at);
    return stray;
}
static int threads() {
    THREADENTRY32 entry{};
    entry.dwSize = sizeof entry;
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    int count = 0;
    for (BOOL more = Thread32First(all, &entry); more; more = Thread32Next(all, &entry)) count += entry.th32OwnerProcessID == GetCurrentProcessId();
    CloseHandle(all);
    return count;
}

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

static void repeat() {
    constexpr int cycles = 100, settled = 20;
    bool ok = true;
    DWORD first_handles = 0, first_heaps = 0;
    int first_threads = 0;
    Holding held[cycles / settled]{};
    Crowd crowd(2);
    for (int cycle = 0; cycle < cycles; cycle++) {
        Recorder r(dll, folder);
        ok &= r.attach();
        for (int i = 0; i < 5; i++) play_hour();
        ok = ok && r.leave() && r.file(L"bin\\collector.resident.txt").empty() && r.file(L"bin\\collector.error.txt").empty();
        if (cycle < settled) {
            Recording all = read_recording(r.replay);
            ok &= all.whole && all.sessions.size() == 1 && all.sessions[0].ended && all.sessions[0].hours >= 5;
        }
        ok &= has(r.status(), "\"state\":\"detached\"") && has(r.status(), "\"drain_complete\":true");
        truth.hours.clear();
        r.close();
        if (!ok) break;
        if (cycle == settled - 1) { first_handles = handles(); first_threads = threads(); first_heaps = heap_count(); }
        if (cycle % settled == settled - 1) held[cycle / settled] = holding();
    }
    double grown = 1e9, blocks = 1e9;
    for (int i = 1; i < cycles / settled; i++) {
        grown = (std::min)(grown, ((double)held[i].outside - (double)held[i - 1].outside) / 1024 / settled);
        blocks = (std::min)(blocks, (double)(held[i].blocks - held[i - 1].blocks) / settled);
    }
    check(ok, "%d times attached, recorded and gone", cycles);
    check(wait_until([&] { return threads() <= first_threads && !stray_threads(); }, 5000), "no thread is left: %d then, %d now", first_threads, threads());
    check(handles() <= first_handles, "no handle is left: %lu then, %lu now", first_handles, handles());
    check(grown < 9 && blocks < 0.5 && heap_count() == first_heaps, "no memory is left but the 8 KiB of the exception counter: %.2f KiB and %.2f blocks for each time, %lu heaps then and %lu now", grown, blocks, first_heaps, heap_count());
    check(original.same(), "the game has its own code back");
}

static void refuse() {
    struct Case { const char *name, *error; Recorder::Lies lies; };
    Recorder::Lies other_start, other_process, bad_witness, cancelled, no_spool, no_phase, other_game, other_dll, other_boundary, other_mode, sampler;
    Recorder::Lies retired;
    retired.mode = 1;
    other_mode.mode = 2;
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
        {"an unknown mode", "names an unknown capture mode", other_mode},
        {"the retired map-only mode", "map-only capture is no longer supported", retired},
        {"a sampler", "worker_sampler requested", sampler},
    };
    Recorder r(dll, folder);
    for (auto &c : cases) {
        r.prepare(c.lies);
        r.inject();
        bool ready = r.wait_ready(60000);
        if (ready) r.leave();
        bool refused = !ready && r.wait_gone();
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
    check(!r.wait_ready(60000) && has(r.file(L"bin\\collector.error.txt"), "event numbers are unknown") && r.wait_gone(), "a damaged recording is not continued");
    check_game();
}

static void unreadable() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    Country *countries = game_world.countries, *nowhere = (Country *)VirtualAlloc(nullptr, 1 << 16, MEM_RESERVE, PAGE_NOACCESS);
    auto play_blind = [&](int hours) {
        for (int i = 0; i < hours; i++) {
            Commands update{[] {}, 0};
            Commands blind{[&] { game_world.countries = countries; game_hourly(&game_world, &update); truth.hours[game_world.hour] = truth.hours[game_world.hour - 1]; game_world.countries = nowhere; }, 1};
            play_batch(&blind);
            Commands restore{[&] { game_world.countries = countries; }, 1};
            play_batch(&restore);
        }
    };
    play_blind(3);
    r.settle();
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    check(has(status, "\"hours\":10,\"dropped_frames\":3,") && has(status, "\"hours_waiting\":0,"), "the status tells of them before any other hour is read");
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

static std::atomic<int64_t> asked, refuse_from, refuse_count, refused;
static decltype(&HeapAlloc) real_alloc;
static decltype(&HeapReAlloc) real_realloc;
static decltype(&VirtualAllocEx) real_reserve;
constexpr DWORD ANYBODY = 0, NOBODY = 1;
static std::atomic<DWORD> refuse_thread{ANYBODY};
static bool refuses() {
    if (refuse_thread != ANYBODY && refuse_thread != GetCurrentThreadId()) return false;
    int64_t n = ++asked - refuse_from;
    bool no = n >= 0 && n < refuse_count;
    refused += no;
    return no;
}
static LPVOID WINAPI poor_alloc(HANDLE heap, DWORD flags, SIZE_T size) { return refuses() ? nullptr : real_alloc(heap, flags, size); }
static LPVOID WINAPI poor_realloc(HANDLE heap, DWORD flags, LPVOID old, SIZE_T size) { return refuses() ? nullptr : real_realloc(heap, flags, old, size); }
static LPVOID WINAPI poor_reserve(HANDLE process, LPVOID at, SIZE_T size, DWORD type, DWORD protect) { return refuses() ? nullptr : real_reserve(process, at, size, type, protect); }
static void refuse_memory(HMODULE module, int64_t from, int64_t count) {
    refused = 0;
    refuse_count = count;
    refuse_from = asked + from;
    replace_import(module, "HeapAlloc", poor_alloc, real_alloc);
    replace_import(module, "HeapReAlloc", poor_realloc, real_realloc);
    replace_import(module, "VirtualAllocEx", poor_reserve, real_reserve);
}
void refuse_all(HMODULE module, int64_t from) { refuse_memory(module, from, INT64_MAX / 2); }
static std::atomic<SIZE_T> refused_size;
static std::atomic<int64_t> refuses_after, refuses_at_most;
static LPVOID WINAPI refuse_read(HANDLE heap, DWORD flags, SIZE_T bytes) {
    if (GetCurrentThreadId() != refuse_thread || refuses_after-- > 0 || refused >= refuses_at_most) return real_alloc(heap, flags, bytes);
    refused_size = bytes;
    ++refused;
    return nullptr;
}
void refuse_reader(HMODULE module, DWORD reader, int64_t after, int64_t at_most) {
    decltype(&HeapAlloc) before;
    real_alloc = HeapAlloc;
    replace_import(module, "HeapAlloc", refuse_read, before);
    refused = 0;
    refuses_after = after;
    refuses_at_most = at_most;
    refuse_thread = reader;
}
void memory_is_back() { refuse_thread = NOBODY; }
int64_t refused_requests() { return refused.load(); }
size_t refused_bytes() { return refused_size.load(); }
static size_t count_wrong(const Session &s, const Verdict &v) {
    bool says_so = s.lost || s.stopped || !s.ended;
    return v.torn + v.stale + v.broken_hours + (s.ended && s.hours != v.frames + s.lost) + (says_so ? 0 : v.holes + v.numbers);
}
static void poor() {
    constexpr int sessions = 30;
    size_t frames = 0, wrong = 0, met = 0;
    bool left = true;
    for (int n = 1; n <= sessions && left; n++) {
        Recorder r(dll, folder);
        truth.hours.clear();
        Crowd crowd(2);
        left &= r.attach();
        for (auto &known : crowd.calls) wait_until([&, before = known.load()] { return known > before + 100; });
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
static void poor_thread() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.settle_status();
    refuse_thread = NOBODY;
    refuse_memory(r.module, 1, INT64_MAX / 2);
    constexpr size_t LIE_READY = 16, MOST = 64;
    std::atomic<bool> go{false};
    std::vector<std::thread> poor;
    auto another = [&] {
        std::atomic<bool> through{false};
        poor.emplace_back([&] { refuse_thread = GetCurrentThreadId(); set_stock(QUIET_ROW, 1, 0); refuse_thread = NOBODY; through = true; while (!go) Sleep(1); });
        while (!through) Sleep(1);
    };
    while (poor.size() < LIE_READY) another();
    for (int i = 0; i < 5; i++) play_hour();
    r.settle();
    check(!r.has_stopped() && refused >= (int64_t)LIE_READY, "%zu threads at once are refused what they ask for, and the recording goes on: %lld refusals", poor.size(), (long long)refused.load());
    while (!r.has_stopped() && poor.size() < MOST) another();
    go = true;
    for (auto &one : poor) one.join();
    for (int i = 0; i < 5; i++) play_hour();
    check(r.wait_done() && r.is_folder_free(), "the recording stops, `done` comes, and the folder is free");
    check(has(r.status(), "\"state\":\"pinned\"") && has(r.file(L"bin\\collector.resident.txt"), "a thread that couldn't be counted") && has(r.file(L"bin\\collector.error.txt"), "a new thread: no memory for its record"), "it stays loaded and says why: %s", r.file(L"bin\\collector.resident.txt").c_str());
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 3);
    check_game();
}
static bool ask_history(const Recorder &r, const std::string &token, const std::string &question) {
    std::wstring name(token.begin(), token.end()), to = r.session + L"\\history-requests";
    std::string wish = token + " " + question;
    CreateDirectoryW(to.c_str(), nullptr);
    write_file(to + L"\\" + name + L".tmp", wish.data(), wish.size());
    return MoveFileExW((to + L"\\" + name + L".tmp").c_str(), (to + L"\\" + name + L".request").c_str(), MOVEFILE_REPLACE_EXISTING) != 0;
}
static bool ask_to_close(const Recorder &r, const std::string &token) {
    return ask_history(r, token, "close 7a0c5f52-94c5-4a53-9a52-3a1b54fd9c10 7");
}
static bool is_answered(const Recorder &r, const std::string &token, DWORD patience) {
    std::wstring name(token.begin(), token.end());
    return wait_until([&] { return r.file((L"history-completed\\" + name + L".ack").c_str()) == token + " ok"; }, patience);
}
static size_t count_of(const std::string &text, const char *part) { size_t n = 0; for (size_t at = 0; (at = text.find(part, at)) != std::string::npos; at++) n++; return n; }
static void question_trap() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_ASKED, TRAP, 1);
    check(ask_to_close(r, "00001-7") && is_answered(r, "00001-7", 10000) && r.reached(AT_ASKED) == 1 && !r.has_stopped(), "a question at which we trapped is answered all the same, and the recording goes on");
    r.rehearse(AT_ASKED, ALWAYS, 0);
    size_t before = count_of(r.file(L"progress"), "the recorder's questions panicked");
    ask_to_close(r, "00002-7");
    wait_until([&] { return !r.file(L"history-requests\\00002-7.waiting").empty(); }, 5000);
    for (int i = 0; i < 40; i++) { play_hour(); r.settle(); Sleep(50); }
    size_t traps = count_of(r.file(L"progress"), "the recorder's questions panicked") - before;
    std::string waiting = r.file(L"history-requests\\00002-7.waiting");
    check(traps >= 2 && traps <= 8, "one that traps each time is tried again after longer and longer pauses: %zu times", traps);
    check(has(waiting, "will try again"), "and the recorder can read why it waits: %s", waiting.c_str());
    r.rehearse(AT_ASKED, NOTHING, 0);
    check(is_answered(r, "00002-7", 20000), "once it doesn't, the recorder has its answer");
    r.settle_status();
    std::string status = r.status();
    check(has(status, "\"state\":\"recording\"") && has(status, "\"error\":null") && has(status, "\"worker_panic\":\"the recorder's questions panicked: "), "the status names the trap, and no error");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 45 && s.lost == 0, "all %llu hours are recorded", s.hours);
    check_game();
}
static void look_loans() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    const std::string other = "release 7a0c5f52-94c5-4a53-9a52-3a1b54fd9c10";
    check(ask_history(r, "00001-7", other) &&
          wait_until([&] { return r.file(L"history-requests\\00001-7.ack") == "00001-7 ok"; }, 10000), "the first has the file");
    check(ask_history(r, "00002-8", other), "a new recorder asks");
    r.rehearse(AT_ASKED, TRAP, 1);
    check(wait_until([&] { return !r.file(L"history-requests\\00001-7.waiting").empty(); }, 10000), "the trap hit the first token");
    check(ask_to_close(r, "00003-8") && is_answered(r, "00003-8", 10000) && !r.has_stopped(), "questions resume after the trap");
    check(r.file(L"history-requests\\00002-8.ack").empty(), "the second still waits for the first");
    write_file(r.session + L"\\history-requests\\00001-7.return", "00001-7", 7);
    check(wait_until([&] { return r.file(L"history-completed\\00001-7.returned") == "00001-7 ok"; }, 10000), "the first gives it back");
    check(wait_until([&] { return r.file(L"history-requests\\00002-8.ack") == "00002-8 ok"; }, 10000), "the second has it now");
    write_file(r.session + L"\\history-requests\\00002-8.return", "00002-8", 7);
    check(wait_until([&] { return r.file(L"history-completed\\00002-8.returned") == "00002-8 ok"; }, 10000), "the second returns it");
    check(r.leave() && r.is_folder_free(), "done and gone");
    check_game();
}
static void question_spoils() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    wait_until([&] { return has(r.status(), "\"hours\":5,"); }, 10000);
    r.rehearse(AT_ASKED, WAIT, 1);
    ask_to_close(r, "00001-7");
    check(wait_until([&] { return r.reached(AT_ASKED) != 0; }), "the question is looked at");
    r.rehearse(AT_QUEUE, TRAP, 1);
    r.rehearse(AT_ASKED, NOTHING, 0);
    check(wait_until([&] { return r.has_stopped(); }, 10000), "a trap has spoilt the list of the hours that wait: the recording ends");
    check(r.wait_done() && r.wait_gone(), "done and gone");
    std::string error = r.file(L"bin\\collector.error.txt");
    check(has(error, "the recorder's questions: trap: ") || has(error, "writing the recording: trap: "), "by name: %s", error.c_str());
    check(!r.file(L"history-requests\\detached").empty() && r.is_folder_free(), "the recorder reads that every recording was let go of");
    check_game();
}
static decltype(&WriteFile) quick_write;
static BOOL WINAPI slow_word(HANDLE file, LPCVOID bytes, DWORD size, LPDWORD written, LPOVERLAPPED how) {
    if (std::string((const char *)bytes, size).find("worker_panic the recorder's questions") != std::string::npos) Sleep(4000);
    return quick_write(file, bytes, size, written, how);
}

static void one_refused(bool asks, bool slowly = false) {
    constexpr int sessions = 16, later = 40;
    auto field = [](const std::string &s, const char *name) {
        size_t at = s.find(std::string("\"") + name + "\":"), from = at + strlen(name) + 3;
        return at == std::string::npos ? std::string("-") : s.substr(from, s.find_first_of(",}", from) - from);
    };
    size_t met = 0, stopped = 0, went_on = 0, silent = 0, nameless = 0;
    for (int n = 1; n <= sessions; n++) {
        Recorder r(dll, folder, n > 1);
        r.session = folder + L"\\session-" + std::to_wstring(n);
        r.bin = r.session + L"\\bin";
        truth.hours.clear();
        if (!r.attach() || !r.reads()) { check(false, "ready for request %d", n); return; }
        for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
        wait_until([&] { return field(r.status(), "hours") == "5"; }, 10000);
        std::string before = r.status();
        CreateDirectoryW((r.session + L"\\history-requests").c_str(), nullptr);
        if (slowly) replace_import(r.module, "WriteFile", slow_word, quick_write);
        refuse_memory(r.module, n, 1);
        if (asks) ask_to_close(r, "00001-7");
        bool came = wait_until([] { return refused != 0; }, 6000);
        wait_until([&] { return r.has_stopped(); }, 1500);
        int played = 0;
        for (; played < later && !r.has_stopped(); played++) { play_hour(); wait_until([&] { return !r.look().unread || r.has_stopped(); }, 5000); Sleep(2); }
        bool has_stopped = wait_until([&] { return r.has_stopped(); }, 300);
        bool left = has_stopped ? r.wait_done() && r.wait_gone() : r.leave();
        std::string after = r.status();
        long long hours = atoll(field(after, "hours").c_str()), lost = atoll(field(after, "dropped_frames").c_str());
        std::string error = field(after, "error"), detail = r.file(L"collector-failure-detail.json");
        bool goes_on = error == "null" && lost <= 2 && hours + lost == 5 + played;
        uint8_t phase = 0;
        bool is_told = error != "null" && error != "-" && witness_of(r, &phase) == 1 && has(detail, "\"requested_bytes\":") && hours >= 5;
        bool is_named = field(after, "session") == field(before, "session") && field(after, "recognised") == "true" && has(after, "politics_capture disabled by attach config");
        met += came; stopped += is_told; went_on += goes_on; silent += !left || !(goes_on || is_told); nameless += !is_named;
        if (!left || !(goes_on || is_told) || !is_named) printf("INFO request %d: stopped %d left %d, %lld hours and %lld lost of %d, error %s, detail '%s'\n%s\n%s\n", n, has_stopped, left, hours, lost, 5 + played, error.c_str(), detail.c_str(), r.file(L"progress").c_str(), after.c_str());
    }
    check(met > sessions / 2, "in %zu of %d sessions one request for memory was refused in a paused game%s", met, sessions, asks ? ", just when the recorder asked something" : "");
    check(silent == 0, "each time every later hour is recorded, or it has stopped by name with its witness: %zu went on, %zu stopped, %zu did neither", went_on, stopped, silent);
    check(nameless == 0, "each last status says whose it is, which build runs and which hooks stay out: %zu don't", nameless);
    check_game();
}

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
    wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() >= 10; }, 30000);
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
static void poor_for_good() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() >= 10; }, 30000);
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
    check(count_wrong(all.sessions[0], v) == 0 && v.frames >= 10, "nothing wrong is recorded in %zu frames", v.frames);
    check_game();
}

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
    HANDLE other = CreateFileW((r.replay + L"\\blocked.txt").c_str(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, CREATE_ALWAYS, 0, nullptr), second = CreateFileW((r.replay + L"\\blocked.txt").c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
    OVERLAPPED from{};
    DWORD written;
    LockFileEx(other, LOCKFILE_EXCLUSIVE_LOCK, 0, 100, 0, &from);
    bool keeps_out = !WriteFile(second, "x", 1, &written, nullptr);
    CloseHandle(second);
    CloseHandle(other);
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(2); }
    if (!keeps_out) {
        printf("NOT RUN a recording that another program locks: a lock keeps nobody from writing here\n");
        check(!r.has_stopped() && r.leave(), "so the recording goes on: called off, done and gone");
        CloseHandle(file);
        check_left(r, nullptr);
        check_session(read_recording(r.replay).sessions.at(1), judge(read_recording(r.replay).sessions.at(1)), 0);
        check_game();
        return;
    }
    check(wait_until([&] { return r.has_stopped(); }, 60000), "the recording stops");
    check(r.wait_done() && r.wait_gone(), "the collector takes itself out");
    CloseHandle(file);
    check_left(r, "the recording can't be written: Windows error 33");
    Recording all = read_recording(r.replay);
    check(all.whole && all.sessions.size() == 2 && !all.sessions[1].ended && all.sessions[1].frames.size() == 10, "the recording is whole up to there");
    check_game();
}

static void quit() {
    Recorder r(dll, folder);
    Crowd crowd;
    Player player;
    check(r.attach(), "ready");
    player.play(20);
    ExitProcess(7);
}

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
void measure_hours(Recorder &r);
void stamps(Recorder &r);
void beside(Recorder &r);

static LONG WINAPI crashed(EXCEPTION_POINTERS *what) {
    HMODULE module = nullptr;
    char name[MAX_PATH] = "no module";
    void *at = what->ExceptionRecord->ExceptionAddress;
    if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const wchar_t *)at, &module)) GetModuleFileNameA(module, name, sizeof name);
    printf("FAIL crashed with %lx at %p, %s+%llx\n", what->ExceptionRecord->ExceptionCode, at, name, (uint64_t)at - (uint64_t)module);
    CONTEXT then = *what->ContextRecord;
    for (int depth = 0; depth < 24 && then.Rip; depth++) {
        DWORD64 base = 0, frame = 0;
        void *data = nullptr;
        RUNTIME_FUNCTION *entry = RtlLookupFunctionEntry(then.Rip, &base, nullptr);
        if (base) GetModuleFileNameA((HMODULE)base, name, sizeof name);
        const char *last = strrchr(name, '\\');
        printf("FAIL   thread %lu, %s+%llx\n", GetCurrentThreadId(), base ? (last ? last + 1 : name) : "no module", (uint64_t)then.Rip - base);
        if (entry) RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, then.Rip, entry, &then, &data, &frame, nullptr);
        else { then.Rip = *(const DWORD64 *)then.Rsp; then.Rsp += 8; }
    }
    TerminateProcess(GetCurrentProcess(), 125);
    return EXCEPTION_CONTINUE_SEARCH;
}

int wmain(int argc, wchar_t **argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    if (argc == 3 && !wcscmp(argv[1], L"inject")) return serve_injections((DWORD)_wtoi(argv[2]));
    if (argc == 4 && !wcscmp(argv[1], L"burn")) return burn((DWORD)_wtoi(argv[3]), (DWORD)_wtoi(argv[2]));
    if (argc < 4) return 2;
    SetUnhandledExceptionFilter(crashed);
    dll = argv[1];
    folder = argv[2];
    std::wstring what = argv[3];
    std::thread([patience = argc > 4 ? _wtoi(argv[4]) : 300] { Sleep(patience * 1000); printf("FAIL it hangs\n"); ExitProcess(124); }).detach();
    for (auto *some : {&more_scenarios, &still_scenarios, &telling_scenarios, &written_scenarios, &noting_scenarios, &busy_scenarios, &tapped_scenarios}) for (auto &s : *some) if (what == s.name) { s.run(); printf("END of %ls\n", s.name); return failures != 0; }
    const Scenario all[] = {
        {L"play", play}, {L"held", held}, {L"unproved", unproved}, {L"passing", passing}, {L"parked", parked}, {L"ending", ending},
        {L"repeat", repeat}, {L"left", left}, {L"bare", bare}, {L"refuse", refuse}, {L"unreadable", unreadable}, {L"quit", quit}, {L"after-quit", after_quit},
        {L"trap-before", trap_before},
        {L"trap-after", trap_after},
        {L"trap-read", [] { outlives(AT_READ, true); }},
        {L"trap-again", [] { trap(AT_READ, "reading an hour: ", true, ALWAYS); }}, {L"trap-again-held", [] { trap(AT_TELL, "reading an hour: ", false, ALWAYS); }},
        {L"trap-kept", [] { outlives(AT_KEPT, true, KEPT); }},
        {L"trap-held", [] { outlives(AT_READ, false); }},
        {L"trap-part", [] { outlives(AT_PART, true); }},
        {L"trap-errand", [] { outlives(AT_ERRAND, true); }}, {L"trap-errand-again", [] { trap(AT_ERRAND, "reading an hour: ", true, ALWAYS); }},
        {L"trap-job", [] { outlives(AT_JOB, true, HAS_EVENTS); }},
        {L"trap-tell", [] { outlives(AT_TELL, true, HAS_EVENTS); }},
        {L"trap-tell-held", [] { outlives(AT_TELL, false, HAS_EVENTS); }},
        {L"trap-locked-read", [] { outlives(AT_LOCKED_READ, true); }},
        {L"trap-locked-hook", trap_locked_hook}, {L"trap-storm", storm},
        {L"refused", [] { one_refused(false); }}, {L"refused-asked", [] { one_refused(true); }}, {L"refused-slow", [] { one_refused(true, true); }}, {L"question-trap", question_trap}, {L"question-spoils", question_spoils},
        {L"look-loans", look_loans}, {L"whole-loans", [] { lay_world(); look_loans(); }},
        {L"trap-write", [] { trap(AT_WRITE, "writing the recording: ", true); }},
        {L"trap-written", [] { trap(AT_WRITTEN, "writing the recording: ", true); }},
        {L"measure", [] { Recorder r(dll, folder); measure(r); }},
        {L"stamps", [] { Recorder r(dll, folder); stamps(r); }},
        {L"beside", [] { Recorder r(dll, folder); beside(r); }},
        {L"measure-hours", [] { Recorder r(dll, folder); measure_hours(r); }},
        {L"trap-runtime", [] { trap(AT_RUNTIME, "the collector's own thread: ", true); }}, {L"trap-steps", trap_steps}, {L"trap-for-good", trap_for_good},
        {L"frame-memory", frame_memory}, {L"unnamed", unnamed}, {L"sleeper", sleeper}, {L"hour-pending", hour_pending}, {L"double-hour", double_hour}, {L"crowded", crowded}, {L"exit-inside", exit_inside}, {L"inside-update", inside_update}, {L"inside-midnight", inside_midnight}, {L"stopped-inside", stopped_inside}, {L"hangs-inside", [] { hangs_inside(false); }}, {L"hangs-behind", [] { hangs_inside(true); }}, {L"hangs-in-ours", hangs_in_ours}, {L"hangs-writing", hangs_writing}, {L"last-overtaken", last_overtaken}, {L"last-owed", last_owed}, {L"last-bare", [] { last_alone(true, true); }}, {L"last-refused", [] { last_alone(true, false); }}, {L"last-unproved", [] { last_alone(false, false); }},
        {L"poor", poor}, {L"poor-thread", poor_thread}, {L"part-written", part_written}, {L"poor-for-good", poor_for_good}, {L"functions", functions}, {L"quit-reading", quit_reading}, {L"blocked", blocked}, {L"ended", ended}, {L"straggler", [] { straggler(false); }}, {L"straggler-foreign", [] { straggler(true); }}, {L"within", within}, {L"cut", cut}, {L"overrun", overrun}, {L"standing", standing}, {L"slow-writer", slow_writer}, {L"lingering", lingering}, {L"leaves-behind", leaves_behind},
        {L"stale-throw", [] { stale(true); }}, {L"stale-trap", [] { stale(false); }},
        {L"trap-escaped", [] { escape(THROW, 3, true); }},
        {L"throw-1", [] { escape(THROW, 1, false); }}, {L"throw-2", [] { escape(THROW, 2, false); }}, {L"throw-3", [] { escape(THROW, 3, false); }},
        {L"raise-1", [] { escape(RAISE, 1, false); }}, {L"raise-3", [] { escape(RAISE, 3, false); }},
    };
    for (auto &s : all) if (what == s.name) { s.run(); printf("END of %ls\n", s.name); return failures != 0; }
    printf("FAIL there is no scenario %ls\n", argv[3]);
    return 2;
}
