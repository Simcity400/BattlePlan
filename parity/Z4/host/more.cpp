#include "scenarios.h"
#include <algorithm>
#include <memory>
#include <psapi.h>
#include <random>

extern "C" void game_enter_full_house(void *state), game_enter_full_house_odd(void *state);
static_assert(offsetof(Seen, vectors) == 144);
extern "C" void game_enter_passage(Seen *), game_enter_survey(Seen *);

struct Registers { uint64_t general[16], flags, spare; uint64_t vectors[16][4]; };
struct State { Registers given, found; };
static_assert(offsetof(State, found) == 656);
constexpr uint64_t FLAGS = 0xed7;
static int cross(void (*house)(void *)) {
    static State state;
    memset(&state, 0, sizeof state);
    for (int i = 0; i < 16; i++) {
        state.given.general[i] = 0x1111111111111111ull * i + 0x77;
        for (int j = 0; j < 4; j++) state.given.vectors[i][j] = 0x0123456789abcdefull * (i * 4 + j + 1);
    }
    state.given.flags = FLAGS;
    house(&state);
    int differ = memcmp(state.given.general, state.found.general, sizeof state.given.general) ? 1 : 0;
    if ((state.found.flags & FLAGS) != FLAGS) differ |= 2;
    for (int i = 0; i < 16; i++) {
        if (memcmp(state.given.vectors[i], state.found.vectors[i], 16)) differ |= 4;
        if (memcmp(state.given.vectors[i] + 2, state.found.vectors[i] + 2, 16)) differ |= 8;
    }
    return differ;
}
// 0: behind a tap everything is as it was before it.
double through_a_tap(int i) { return cross(i % 2 ? game_enter_full_house_odd : game_enter_full_house); }
static __declspec(noinline) void fill_the_stack() { volatile uint64_t words[4096]; for (auto &word : words) word = 0x5a5a5a5a5a5a5a5a; }
static bool has_wide() { return IsProcessorFeaturePresent(PF_AVX_INSTRUCTIONS_AVAILABLE); }

static size_t count_missing_works(const Session &s, size_t from) {
    size_t at = from, wrong = 0;
    for (auto &f : s.frames) for (auto &e : f.events) {
        FortWork how;
        switch (e.hook) { case BUILD: how = BUILT; break; case RAZE: how = RAZED; break; case DRILL: how = DRILLED; break; case REPAIR: how = REPAIRED; break; case WIDEN: how = WIDENED; break; default: continue; }
        if (at >= truth.works.size()) { wrong++; continue; }
        const Work &w = truth.works[at++];
        wrong += w.how != how || w.row != e.fields[0] || (uint64_t)w.amount != e.fields[1];
    }
    return wrong + (truth.works.size() - at);
}

static void kinds() {
    Recorder r(dll, folder);
    if (has_wide()) check(cross(game_enter_full_house) == 0 && cross(game_enter_full_house_odd) == 0, "unhooked, the test finds every register as it was");
    Seen bare{}, passed{}, surveyed{}, over{};
    game_enter_passage(&bare);
    game_enter_survey(&over);
    check(r.attach(), "ready");
    size_t from = truth.works.size();
    for (int i = 0; i < 60; i++) play_hour();
    int differ = has_wide() ? cross(game_enter_full_house) | cross(game_enter_full_house_odd) : 0;
    check(!(differ & 7), "behind a tap the game finds its 15 registers, the flags, and XMM0 to XMM15 as they were, at both alignments of the stack");
    check(!(differ & 8), "behind a tap the upper halves of YMM0 to YMM15 are as they were, though the callback faulted and copied blocks");
    game_enter_passage(&passed);
    game_enter_survey(&surveyed);
    bare.general[1] = passed.general[1]; over.general[1] = surveyed.general[1];
    check(!memcmp(&bare, &passed, sizeof bare), "a function whose hook jumps on finds every register, the flags and XMM0 to XMM15 as its caller left them");
    check(!memcmp(&over, &surveyed, sizeof over), "so does one whose hook lies over the call");
    for (int i = 0; i < 8; i++) { Commands drills{[] { fill_the_stack(); build(DRILLED, 3, 5); }, 1}; game_batch(&drills); }
    for (int i = 0; i < 3; i++) play_hour();
    quiet_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check_session(s, v, 0);
    size_t carried = 0, looks = 0, right = 0, drilled = 0, cleared = 0;
    for (auto &f : s.frames) {
        carried += f.forts_carried;
        for (auto &e : f.events) if (e.hook == FULL_HOUSE || e.hook == FULL_HOUSE_ODD) { looks++; right += e.fields[1] == 0x1111111111111111ull + 0x77 && (e.fields[2] & FLAGS) == FLAGS; }
        for (auto &e : f.events) if (e.hook == DRILL) { drilled++; cleared += !e.fields[4] && !e.fields[5]; }
    }
    check(v.stale == 0 && carried > 50, "each fort has its exact level in each hour, though %zu frames carried those without a mark", carried);
    check(count_missing_works(s, from) == 0 && truth.works.size() > from + 200, "each of %zu works is told once, in order, with its fort and amount", truth.works.size() - from);
    check(drilled > 20 && cleared == drilled, "what the callback before the game's function leaves alone is 0 for the one behind it, whatever the stack held: %zu of %zu", cleared, drilled);
    check(!has_wide() || (looks == 2 && right == 2), "a tap sees the game's registers: %zu of %zu", right, looks);
    for (int i = 0; i < 3; i++) play_hour();
    check_game();
}

static void kinds_throw(FortWork how, const char *name) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    int64_t before = game_world.forts[3].level;
    bool caught = false;
    size_t works = truth.works.size();
    Commands commands{[&] { try { fort_mood = THROW; build(how, 3, 5); } catch (const Refused &) { caught = true; } }, 1};
    play_batch(&commands);
    check(caught && game_world.forts[3].level == before + (how == DRILLED ? 5 : 10) && truth.works.size() == works, "the game catches its own exception, after the change");
    check(r.look().inside == 0, "the thread is in no hook any more");
    for (int i = 0; i < 5; i++) play_hour();
    check(r.wait_done(), "the collector finishes the recording by itself");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 2);
    std::string error = r.file(L"bin\\collector.error.txt");
    check(has(error, (std::string(name) + ": the game threw an exception through it").c_str()) && has(r.status(), "\"state\":\"pinned\""), "it says which hook it was: %s", error.c_str());
    check(original.same(), "the game has its own code back");
    check_game();
}

static void inside_table() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    std::atomic<bool> there{false}, go{false};
    static std::function<void()> wait;
    wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { Commands commands{[&] { fort_does = &wait; build(REPAIRED, 4, 6); }, 1}; play_batch(&commands); });
    while (!there) Sleep(1);
    SetEvent(r.detach);
    check(wait_until([] { return original.same(BATCH); }), "called off");
    Sleep(200);
    check(!original.same(REPAIR), "the hook over that call stays while the call is under way");
    go = true;
    slow.join();
    check(r.wait_done() && r.wait_gone(), "done and gone");
    check_left(r, nullptr);
    for (int i = 0; i < 3; i++) play_hour();
    check_game();
}

static void stray() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    build(BUILT, 2, 9);
    check(wait_until([&] { return r.has_stopped(); }, 60000), "a change that nobody sees the end of stops the recording");
    for (int i = 0; i < 5; i++) play_hour();
    check(r.leave(), "done and gone");
    check_left(r, "build: the game came here outside of every hooked writer");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 4);
    check_game();
}

static void straggler_tail() {
    Recorder r(dll, folder);
    std::atomic<bool> go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread late([&] { stock_does = &wait; game_tribute(&game_world.countries[QUIET_ROW], 5000, 0); });
    while (!there) Sleep(1);
    check(r.attach(), "ready although a writer is under way");
    std::string progress = r.file(L"progress");
    check(has(progress, " site_tail tribute 0x") && !has(progress, "site_tail strike") && !has(progress, "nobody can tell"), "it is known which function ends in which");
    int32_t first = game_world.hour + 1;
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(5); }
    go = true;
    late.join();
    check(wait_until([&] { return r.look().admitted != 0; }, 30000), "once it is out, captures begin");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn == 0, "its half-done change was never read: %zu torn values", v.torn);
    check(v.stale == 0 && v.frames >= 9 && !s.frames.empty() && s.frames[0].lost_before == (uint64_t)(s.frames[0].hour - first), "the hours until then are lost by count, and %zu are right", v.frames);
    check_game();
}

static bool shows(const std::vector<Row> &rows, uint64_t save, int64_t (*saved)(uint64_t, uint32_t)) {
    for (uint32_t i = 0; i < rows.size(); i++) if (rows[i].stock != saved(save, i) || rows[i].mirror != -rows[i].stock) return false;
    return true;
}
static int64_t nothing(uint64_t, uint32_t) { return 0; }
struct Told {
    std::vector<Row> stocks = std::vector<Row>(ROWS), forts = std::vector<Row>(FORTS);
    void add(const Frame &f) { for (auto &row : f.changed) stocks.at(row.row) = row; for (auto &row : f.forts) forts.at(row.row) = row; }
};
static void load(bool asks) {
    Recorder r(dll, folder);
    game_world.wants_loads = asks;
    for (int i = 0; i < 3; i++) play_hour();
    check(r.attach(), "ready");
    int32_t came = game_world.hour;
    std::vector<int32_t> hours;
    for (int turn = 0; turn < 3; turn++) {
        for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
        std::atomic<bool> there{false}, go{false};
        std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
        std::thread slow([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
        while (!there) Sleep(1);
        quiet_hour([] { build(BUILT, 1, 1); });
        std::thread([] { set_stock(3, 1, 0); }).join();
        wait_until([&] { return !r.look().gate; });
        go = true;
        slow.join();
        check(r.look().unread == 1, "turn %d: an hour ended that nobody has read", turn + 1);
        hours.push_back(game_world.hour);
        uint64_t save = (uint64_t)turn + 2;
        if (turn == 0) game_world_load(&game_world, save);
        if (turn == 1) game_enter_reset(&game_world);
        if (turn == 2) game_world_delete(&game_world);
        check(wait_until([&] { return !r.look().unread; }, 5000), "turn %d: it is read before the load goes on", turn + 1);
        if (turn == 2) for (uint32_t i = 0; i < ROWS; i++) { game_world.countries[i].stock = saved_stock(save, i); game_world.countries[i].mirror = -saved_stock(save, i); }
        if (turn == 2) for (uint32_t i = 0; i < FORTS; i++) { game_world.forts[i].level = saved_level(save, i); game_world.forts[i].mirror = -saved_level(save, i); }
        truth.hours.clear();
        note_hour();
        quiet_hour();
        r.settle();
    }
    for (int i = 0; i < 5; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t old = 0, torn = 0, firsts = 0, whole = 0, right = 0, mixed = 0;
    uint64_t lost = 0, frames = 0, loaded = 0;
    Told told;
    for (size_t i = 0; i < s.frames.size(); i++) {
        const Frame &f = s.frames[i];
        lost += f.lost_before;
        frames += !f.loaded;
        loaded += f.loaded;
        told.add(f);
        for (auto &row : told.stocks) torn += row.stock != -row.mirror;
        for (auto &row : told.forts) torn += row.stock != -row.mirror;
        for (int32_t hour : hours) old += !f.loaded && f.hour == hour;
        for (auto &e : f.events) mixed += e.world > f.world || e.world == 0;
        if (i && f.world == s.frames[i - 1].world) continue;
        firsts++;
        whole += !f.carried && !f.forts_carried;
        if (firsts == 1) right++;
        else if (firsts == 3) right += shows(told.stocks, 0, nothing) && shows(told.forts, 0, nothing);
        else right += shows(told.stocks, firsts == 2 ? 2 : 4, saved_stock) && shows(told.forts, firsts == 2 ? 2 : 4, saved_level);
    }
    check(old == 3, "each hour that waited as a save was loaded is read before the old world goes: %zu of 3", old);
    check(torn == 0 && firsts == 4 && right == 4, "the first frame of each of %zu worlds has all its values and none of the world before it: %zu do", firsts, right);
    check(whole == 4, "nothing is carried from one world into the next: %zu are whole", whole);
    check(loaded == (asks ? 4u : 0u) && (!asks || s.frames[0].hour == came), "%llu frames show a world before its first update", loaded);
    check(s.hours == frames + s.lost && s.lost == 0 && s.lost_to_load == 0 && lost == 0, "each of %llu hours is a frame (%llu), and none is lost to a load", s.hours, frames);
    check(has(r.status(), "\"hours_lost_to_load\":0"), "the status says so too");
    check(mixed == 0, "each event says in which world it happened");
    check_game();
}

static void load_while_reading() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) play_hour();
    r.settle();
    r.rehearse(AT_READ, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture is under way");
    std::atomic<bool> loaded{false};
    std::thread loader([&] { game_world_load(&game_world, 9); loaded = true; });
    Sleep(100);
    check(!loaded, "the load waits until the old world is read");
    r.rehearse(AT_READ, NOTHING, 0);
    loader.join();
    for (int i = 0; i < 5; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn + v.stale == 0 && s.lost == 0, "every frame shows one world and not two: %zu torn, %zu old values", v.torn, v.stale);
    check_game();
}

static void refused_family() {
    Recorder r(dll, folder);
    strcpy_s(game_missing, "levy");
    check(r.attach(), "ready although a function of the stocks isn't there");
    std::string progress = r.file(L"progress"), status = r.status();
    check(original.same(SET_STOCK) && original.same(GRANT) && original.same(LEVY) && original.same(RENAME) && !original.same(STRIKE) && !original.same(FORECAST), "its whole family stays out, and so do the names, which stand on it; the others stand");
    check(has(progress, "hook family stocks not installed: the game has no levy\n") && has(progress, "hook family names not installed: forwarder stocks not installed: the game has no levy\n"), "both are named, with the reason");
    check(has(status, "\"failed_hook_families\":[{\"family\":\"stocks\",\"site\":\"set_stock, grant, levy, tribute\",\"stage\":\"sentinel\",\"cause\":\"the game has no levy\",\"refusal\":\"hook family stocks not installed: the game has no levy\"},{\"family\":\"names\""), "in the status too, in the words of the Rust collector");
    for (int i = 0; i < 40; i++) { play_hour(); char name[] = "9/1 nobody hears this"; game_rename(&game_world.countries[4], name, sizeof name - 1); }
    r.settle();
    r.settle_status();
    r.settle_status();
    check(has(r.status(), "\"stocks\":\"the game has no levy\",") && has(r.status(), "\"watched\":[false,true,false]"), "a reader hears why, and that its table is blind");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t carried = 0, known = 0;
    for (auto &f : s.frames) { carried += f.forts_carried; known += f.knows_names; }
    check(v.torn + v.stale + v.holes + v.numbers + v.broken_hours == 0 && v.frames >= 39 && v.carried == 0, "its table is read whole at each of %zu hours, and is right: %zu old values", v.frames, v.stale);
    check(carried > 30 && v.events > 0, "the other table is still carried (%zu), and the other hooks report", carried);
    check(known == 0 && v.names == 0, "the recording says that nobody listened for names");
    strcpy_s(game_missing, "survey");
    check(r.attach(), "ready although a function of the looks isn't there");
    check(original.same(FORECAST) && original.same(PASSAGE) && !original.same(SET_STOCK), "the forecasts, which stand on them, are taken out again");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    strcpy_s(game_missing, "batch");
    truth.ends_with_update = true;
    check(r.attach(), "ready although the batch isn't there");
    for (int i = 0; i < 20; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr, "unproven");
    s = read_recording(r.replay).sessions.at(2);
    v = judge(s);
    check(v.torn + v.stale + v.broken_hours == 0 && v.frames >= 19 && v.held == v.frames, "all %zu captures held the game straight after the update", v.frames);
    truth.ends_with_update = false;
    for (const char *essential : {"hourly", "world_load"}) {
        strcpy_s(game_missing, essential);
        r.prepare({});
        r.inject();
        bool refused = !r.wait_ready(60000) && r.wait_gone();
        std::string why = r.file(L"bin\\collector.error.txt");
        check(refused && has(why, "essential hook family not installed") && has(why, essential) && original.same(), "without %s nothing is recorded, and the game is as before: %s", essential, why.c_str());
    }
    check_game();
}
static void refused_alone() {
    Recorder r(dll, folder);
    strcpy_s(game_missing, "widen");
    check(r.attach(), "ready although the call of one function isn't there");
    check(original.same(WIDEN) && !original.same(DRILL) && !original.same(REPAIR) && !original.same(BUILD) && !original.same(SET_STOCK), "it stays out alone: the others that change the same table stand");
    size_t from = truth.works.size();
    for (int i = 0; i < 40; i++) play_hour();
    quiet_hour();
    r.settle();
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    check(has(status, "\"failed_hook_families\":[{\"family\":\"widenings\",\"site\":\"widen\",\"stage\":\"sentinel\",\"cause\":\"the game has no widen\",\"refusal\":\"hook family widenings not installed: the game has no widen\"},{\"family\":\"politics_changes\",\"site\":\"\",\"stage\":\"construction\",\"cause\":\"politics_capture disabled by attach config\"") && !has(status, "\"family\":\"scripted_"), "it is named with the reason, and beside it only the politics that this recorder doesn't want");
    check(has(status, "\"watched\":[true,false,false]"), "the table that it changes is blind, and no other");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t forts_carried = 0, widened = 0, told = 0;
    for (auto &f : s.frames) { forts_carried += f.forts_carried; for (auto &e : f.events) told += e.hook == DRILL || e.hook == REPAIR || e.hook == BUILD || e.hook == RAZE; }
    for (size_t i = from; i < truth.works.size(); i++) widened += truth.works[i].how == WIDENED;
    check(v.torn + v.stale + v.holes + v.numbers + v.broken_hours == 0 && v.frames >= 39 && forts_carried == 0, "the forts are read whole at each of %zu hours, and are right: %zu old values", v.frames, v.stale);
    check(v.carried > 30, "the stocks are still carried (%zu)", v.carried);
    check(widened > 50 && told + widened == truth.works.size() - from, "the others still tell their %zu works; the %zu it would have told are missing", told, widened);
    game_missing[0] = 0;
    Recorder::Lies shows;
    shows.points = true;
    check(r.attach(shows), "ready with a scripted map of a mod");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.settle_status();
    r.settle_status();
    status = r.status();
    check(has(status, "\"family\":\"scripted_victory_points\"") && !has(status, "\"family\":\"widenings\"") && has(status, "\"watched\":[true,false,false]"), "what only such a map shows is asked for: it is named as missing, and the table that needs it is blind");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}
static decltype(&GetThreadContext) quick_context;
static std::atomic<DWORD> answers_late;
static BOOL WINAPI later_context(HANDLE thread, CONTEXT *context) {
    if (GetThreadId(thread) == answers_late) Sleep(10);
    return quick_context(thread, context);
}
static void busy_family() {
    Recorder r(dll, folder);
    std::atomic<bool> stop{false};
    std::thread walker([&] { while (!stop) YieldProcessor(); });
    HANDLE thread = walker.native_handle();
    alignas(16) CONTEXT there{}, here;
    there.ContextFlags = CONTEXT_FULL;
    SuspendThread(thread);
    GetThreadContext(thread, &there);
    here = there;
    here.Rip = (DWORD64)(void *)game_forecast + 1;
    SetThreadContext(thread, &here);
    answers_late = GetThreadId(thread);
    hold_the_attach(r, [&] { replace_import(r.module, "GetThreadContext", later_context, quick_context); });
    check(r.wait_ready(), "ready although a thread stands in the way of one hook");
    answers_late = 0;
    check(original.same(FORECAST) && !original.same(STRIKE) && has(r.status(), "\"family\":\"forecasts\",\"site\":\"forecast\",\"stage\":\"publication\",\"cause\":\"the hooks can't be placed: a thread stayed in the way\""), "its family stays out by name, the others stand");
    std::string progress = r.file(L"progress");
    size_t first = progress.find(" install "), placed = progress.find("hooks_placed stops=");
    unsigned long long stops = 0, stood = 0, last = 0, began = 0, ended = 0;
    if (first != std::string::npos && placed != std::string::npos) {
        sscanf(progress.c_str() + placed, "hooks_placed stops=%llu total_us=%llu longest_us=%llu", &stops, &stood, &last);
        began = strtoull(progress.c_str() + progress.rfind('\n', first) + 1, nullptr, 10);
        ended = strtoull(progress.c_str() + progress.rfind('\n', placed) + 1, nullptr, 10);
    }
    unsigned long long tries = max(stops, 2ull) - 1, runs = min((stood - last) / tries / 10, 1800ull);
    check(stops > 1 && ended > began && (ended - began) * 11 > tries * runs * 10, "while we wait for it the game runs a hundred times as long as it stood, or for two seconds: it stood %.1f of %llu ms, in %llu stops", (double)stood / 1e3, ended - began, stops);
    SetThreadContext(thread, &there);
    ResumeThread(thread);
    stop = true;
    walker.join();
    check(wait_until([&] { return r.look().admitted != 0; }), "captures may begin");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

static uint32_t crc32(const uint8_t *bytes, size_t length) {
    uint32_t crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
int witness_of(const Recorder &r, uint8_t *phase) {
    std::string w = r.file(L"collector-failure.bin");
    if (w.size() != 256 || w.compare(0, 8, std::string("H4OOM\0\0\0", 8)) || w[8] != 1 || w[9]) return -1;
    uint32_t sum;
    memcpy(&sum, w.data() + 252, 4);
    if (sum != crc32((const uint8_t *)w.data(), 252)) return -1;
    *phase = (uint8_t)w[11];
    if (!w[11] && !w[12]) return w[10] || w[13] ? -1 : 0;
    return w[11] >= 1 && w[11] <= 16 && w[12] >= 1 && w[12] <= 5 && !(w[13] & ~7) ? 1 : -1;
}
static bool finalize(const Recorder &r, const char *what) {
    wchar_t cli[MAX_PATH * 4];
    if (!GetEnvironmentVariableW(L"RUST_CLI", cli, ARRAYSIZE(cli))) { printf("NOT RUN today's app on %s: RUST_CLI names no program\n", what); return false; }
    std::wstring line = L"\"" + std::wstring(cli) + L"\" dev finalize \"" + r.session + L"\" --out \"" + r.replay + L"\"";
    STARTUPINFOW start{};
    start.cb = sizeof start;
    PROCESS_INFORMATION child;
    if (!CreateProcessW(nullptr, line.data(), nullptr, nullptr, FALSE, 0, nullptr, nullptr, &start, &child)) { check(false, "today's app starts"); return false; }
    WaitForSingleObject(child.hProcess, 60000);
    CloseHandle(child.hThread);
    CloseHandle(child.hProcess);
    return true;
}
static int turns_of(const Recorder &r) {
    std::string status = r.status();
    size_t at = status.find("\"turns\":");
    return at == std::string::npos ? 0 : atoi(status.c_str() + at + 8);
}
static void between() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    int before = turns_of(r);
    uint64_t since = GetTickCount64();
    bool had = wait_until([&] { return turns_of(r) >= before + 2; }, 60000);
    uint64_t took = GetTickCount64() - since;
    check(had && took >= 4000, "while no hour ends the writer has a turn every five seconds: two in %llu ms", took);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.ended && s.lost == 0 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "its turns cost no hour");
    check_game();
}
static void requests() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    auto ask = [&](const wchar_t *below, const std::wstring &token, const std::string &text) {
        std::wstring to = r.session + L"\\" + below;
        CreateDirectoryW(to.c_str(), nullptr);
        write_file(to + L"\\" + token + L".tmp", text.data(), text.size());
        return MoveFileExW((to + L"\\" + token + L".tmp").c_str(), (to + L"\\" + token + L".request").c_str(), MOVEFILE_REPLACE_EXISTING) != 0;
    };
    const std::string campaign = "21b7cc84-3028-4f65-8e0d-adf2f37ca1a6";
    uint64_t slowest = 0;
    bool all = true;
    for (int i = 0; i < 5; i++) {
        std::string token = "0000" + std::to_string(i) + "-7";
        std::wstring name(token.begin(), token.end());
        uint64_t since = GetTickCount64();
        all &= ask(L"history-requests", name, token + " close " + campaign + " 7") && wait_until([&] { return r.file((L"history-completed\\" + name + L".ack").c_str()) == token + " ok"; }, 20000);
        uint64_t took = GetTickCount64() - since;
        if (took > slowest) slowest = took;
    }
    check(all && slowest < 2000, "in a paused game the recorder has its answer without waiting for the writer's next turn: %llu ms at the longest", slowest);
    check(ask(L"history-requests", L"00009-7", "00009-7 release " + campaign) && wait_until([&] { return r.file(L"history-requests\\00009-7.ack") == "00009-7 refused the campaign is recording"; }, 20000), "a refusal is an answer");
    check(ask(L"refresh-requests", L"7-1", "7-1") && wait_until([&] { return r.file(L"refresh-requests\\7-1.ack") == "7-1" && GetFileAttributesW((r.session + L"\\refresh-requests\\7-1.request").c_str()) == INVALID_FILE_ATTRIBUTES; }, 20000), "a refresh is noted");
    check(!has(r.status(), "\"refreshes\":1"), "no hour is there yet that could hear of it");
    for (int i = 0; i < 2; i++) { play_hour(); r.settle(); }
    check(wait_until([&] { return has(r.status(), "\"refreshes\":1,"); }, 10000), "the next hour hears of it, and only that one");
    check(r.file(L"history-requests\\detached").empty(), "nobody has let go of a recording yet");
    check(r.leave(), "called off, done and gone");
    check(!r.file(L"history-requests\\detached").empty(), "the recorder reads that every recording was let go of");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.ended && s.lost == 0 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "the questions cost no hour");
    check_game();
}
void refuse_all(HMODULE module, int64_t from);
static void files() {
    Recorder r(dll, folder);
    uint8_t phase = 0;
    check(r.attach(), "ready");
    std::string status = r.status();
    check(has(status, "{\"state\":\"recording\",\"session\":") && has(status, "\"build\":{\"recognised\":true,\"warning\":null,\"withheld\":[]}") && has(status, "\"sample_boundary\":\"after_hourly_update\"") && has(status, "\"worker_panic\":null"), "the status has the fields of the Rust collector");
    for (int i = 0; i < 30; i++) { play_hour(); r.settle(); }
    wait_until([&] { status = r.status(); return has(status, "\"hours\":30,"); }, 10000);
    check(has(status, "\"hours\":30,\"dropped_frames\":0,") && has(status, "\"hourly\":{\"kind\":\"detour\",\"calls\":30,\"escaped\":0,"), "it counts the hours in the recording, and the calls of each family");
    check(has(status, "\"family\":\"politics_changes\",\"site\":\"\",\"stage\":\"construction\",\"cause\":\"politics_capture disabled by attach config\"") && has(status, "\"politics\":\"politics_capture disabled by attach config\""), "a family that the recorder doesn't want stays out by name, and a reader hears the same words");
    check(has(status, "\"mode\":\"full\",\"stocks\":null,") && has(status, "\"watched\":[true,true,false],\"cpp_exceptions\":0}"), "a reader hears which families stand, which watches are blind, the recording's mode and the exceptions");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    std::string progress = r.file(L"progress");
    unsigned long long last = 0, at = 0;
    bool grows = !progress.empty() && progress.back() == '\n';
    for (size_t from = 0; from < progress.size(); from = progress.find('\n', from) + 1) {
        int used = 0;
        grows &= sscanf(progress.c_str() + from, "%llu %n", &at, &used) == 1 && used > 1 && at >= last && progress.find('\n', from) - from < 160;
        last = at;
    }
    check(grows, "each line of `progress` is a time in milliseconds and a step");
    size_t place = 0;
    bool in_order = true;
    for (const char *step : {" attach_started\n", " output_reserved\n", " history_loaded\n", " install worlds\n", " install hourly\n", " workers_started\n", " ready\n", " detach_requested\n", " hourly_restored 1\n", " final_hour_read 1\n", " acquisitions_quiet\n", " restored\n", " spool_finished\n", " released\n", " done\n"}) {
        size_t found = progress.find(step, place);
        if (found == std::string::npos) { in_order = false; printf("INFO no %s", step); break; }
        place = found;
    }
    check(in_order, "the steps the recorder looks for are there, in their order");
    check(witness_of(r, &phase) == 0 && r.file(L"collector-failure-detail.json").empty(), "nothing failed, so the witness is as the recorder left it");
    check(r.file(L"not-continued.json").empty() && r.file(L"status.json.tmp").empty(), "no other file is there");
    if (finalize(r, "a session that was called off")) {
        std::string completed = r.file(L"completed.json");
        check(has(completed, "\"drain_complete\": true") || has(completed, "\"drain_complete\":true"), "today's app ends the session: %s", completed.c_str());
    }
    DeleteFileW((r.session + L"\\completed.json").c_str());
    check(r.attach(), "ready again");
    for (int i = 0; i < 5; i++) play_hour();
    refuse_all(r.module, 3);
    for (int i = 0; i < 10; i++) { play_hour(); Sleep(1); }
    check(r.wait_done(), "without memory it ends by itself");
    check(witness_of(r, &phase) == 1, "the witness tells of a failure, in the phase %u", phase);
    std::string detail = r.file(L"collector-failure-detail.json");
    check(has(detail, "{\"session\":") && has(detail, "\"process_start_time\":") && has(detail, "\"family\":\"") && has(detail, "\"requested_bytes\":") && detail.back() == '\n', "and how much was asked for: %s", detail.c_str());
    if (finalize(r, "a session without memory")) check(has(r.file(L"completed.json"), "allocation_failed"), "today's app reads the same: %s", r.file(L"completed.json").c_str());
}

static bool goes_on(const Recorder &r) {
    std::string old = r.status();
    return wait_until([&] { std::string now = r.status(); return !now.empty() && now != old; }, 4000);
}
static void witness_slow() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) { quiet_hour(); r.settle(); }
    r.settle_status();
    r.rehearse(AT_WITNESS, WAIT, 1);
    refuse_all(r.module, 1);
    std::thread poor([] { strike(1, truth.struck[1] + 1); });
    check(wait_until([&] { return r.reached(AT_WITNESS) != 0; }), "memory has run out, and what we say of it is on its way to a slow disk");
    // Longer than we look for a thread that is still in a hook.
    bool early = r.wait_done(15000);
    check(!early, "the end waits for it");
    if (!early) r.rehearse(AT_WITNESS, NOTHING, 0);
    uint8_t phase = 0;
    check(r.wait_done(), "done");
    check(witness_of(r, &phase) == 1 && has(r.file(L"collector-failure-detail.json"), "\"requested_bytes\":"), "the witness and its detail are both there, in the phase %u", phase);
    poor.join();
}
static void slow_finish() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    wait_until([&] { return has(r.status(), "\"hours\":5,"); }, 10000);
    r.rehearse(AT_WRITE, WAIT, 1);
    for (int i = 0; i < 20; i++) { play_hour(); r.settle(); }
    SetEvent(r.detach);
    check(wait_until([&] { return r.reached(AT_WRITE) != 0 && has(r.file(L"progress"), " acquisitions_quiet\n"); }), "called off while a slow disk has 20 hours to take");
    bool told = wait_until([&] { return has(r.file(L"progress"), " still_writing 20\n"); }, 5000), fresh = goes_on(r) && goes_on(r);
    std::string status = r.status();
    check(told && fresh && has(status, "\"hours\":5,\"dropped_frames\":0,") && has(status, "\"hours_waiting\":20,"), "the status and the steps go on, and call none of them lost");
    r.rehearse(AT_WRITE, NOTHING, 0);
    check(r.wait_done() && r.wait_gone(), "done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 25 && s.lost == 0, "all %llu are recorded", s.hours);
    check_session(s, judge(s), 0);
    check_game();
}
static std::atomic<bool> holds_answers, holds_one;
static decltype(&WriteFile) plain_write;
static BOOL WINAPI held_write(HANDLE file, LPCVOID bytes, DWORD size, LPDWORD written, LPOVERLAPPED how) {
    wchar_t path[2048];
    if (holds_answers && GetFinalPathNameByHandleW(file, path, ARRAYSIZE(path), 0) && wcsstr(path, L"history-requests")) { holds_one = true; while (holds_answers) Sleep(1); }
    return plain_write(file, bytes, size, written, how);
}
static void slow_answers() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    replace_import(r.module, "WriteFile", held_write, plain_write);
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    holds_answers = true;
    std::wstring to = r.session + L"\\history-requests";
    const char wish[] = "00001-7 close 21b7cc84-3028-4f65-8e0d-adf2f37ca1a6 7";
    CreateDirectoryW(to.c_str(), nullptr);
    write_file(to + L"\\00001-7.tmp", wish, sizeof wish - 1);
    MoveFileExW((to + L"\\00001-7.tmp").c_str(), (to + L"\\00001-7.request").c_str(), MOVEFILE_REPLACE_EXISTING);
    check(wait_until([] { return holds_one.load(); }), "the answer to a question is on its way to a slow disk");
    check(goes_on(r) && goes_on(r), "the status goes on");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    SetEvent(r.detach);
    check(wait_until([&] { return read_recording(r.replay).sessions.at(0).ended; }, 10000), "a detach is heard at once, and the recording gets its end");
    holds_answers = false;
    check(r.wait_done() && r.wait_gone(), "done and gone");
    check(!r.file(L"history-requests\\detached").empty(), "the recorder reads that every recording was let go of");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.hours == 8 && s.lost == 0, "all %llu hours are recorded", s.hours);
    check_game();
}

static void not_continued() {
    Recorder r(dll, folder);
    uint8_t foreign[] = {4, 0, 0, 0, 0xfb, 0xff, 0xff, 0xff, 4, 0, 0, 0, 0, 0, 0, 0};
    uint32_t sum = crc32(foreign + 8, 4);
    memcpy(foreign + 12, &sum, 4);
    FILE *f = _wfopen((r.replay + L"\\proof.recording").c_str(), L"wb");
    fwrite(foreign, 1, sizeof foreign, f);
    fclose(f);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.wait_done(60000) && r.wait_gone(), "it leaves by itself");
    check_left(r, nullptr);
    std::string told = r.file(L"not-continued.json");
    check(told == "{\"campaign\":\"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6\",\"reason\":\"another \\\"program\\\" wrote it\",\"new_file\":true}", "the campaign and the reason stand in the file, byte for byte as Rust writes them: %s", told.c_str());
    f = _wfopen((r.replay + L"\\proof.recording").c_str(), L"rb");
    fseek(f, 0, SEEK_END);
    check(ftell(f) == sizeof foreign, "nothing was written into a file that isn't ours");
    fclose(f);
    check_game();
}

static void damaged_length() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 20; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    std::wstring path = r.replay + L"\\proof.recording";
    FILE *f = _wfopen(path.c_str(), L"r+b");
    uint32_t first = 0, length = 0;
    fread(&first, 4, 1, f);
    fseek(f, (long)first + 12, SEEK_SET);
    fread(&length, 4, 1, f);
    length += 0x100000;
    fseek(f, (long)first + 12, SEEK_SET);
    fwrite(&length, 4, 1, f);
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    fclose(f);
    r.prepare({});
    r.inject();
    bool refused = !r.wait_ready(60000);
    std::string why = r.file(L"bin\\collector.error.txt");
    if (!refused) r.leave();
    check(refused && has(why, "event numbers are unknown") && r.wait_gone(), "a damaged length is not taken for the end: %s", why.c_str());
    f = _wfopen(path.c_str(), L"rb");
    fseek(f, 0, SEEK_END);
    check(ftell(f) == size, "nothing was cut off or written over");
    fclose(f);
    check_game();
}

static decltype(&SetThreadSelectedCpuSets) real_select;
static std::vector<ULONG> asked_for;
static BOOL WINAPI select_seen(HANDLE thread, const ULONG *sets, ULONG count) {
    BOOL done = real_select(thread, sets, count);
    if (done && count) asked_for.assign(sets, sets + count); // none: somebody hurries and runs anywhere
    return done;
}
/* `few`: the game may use so many of the computer's processors, its last ones, and everything has to be as on a computer that has no more. */
static void cores(int few) {
    Recorder r(dll, folder);
    ULONG length = 0;
    alignas(8) static uint8_t bytes[65536];
    GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, nullptr, 0);
    struct Set { uint32_t id; uint8_t processor, core; };
    std::vector<Set> sets;
    DWORD_PTR ours = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &ours, &all);
    if (few) {
        DWORD_PTR last = 0;
        for (int bit = 63; bit >= 0 && few; bit--) if (ours >> bit & 1) { last |= (DWORD_PTR)1 << bit; few--; }
        if (few || last == ours) { printf("NOT RUN on few processors: this computer has no more\n"); return; }
        check(SetProcessAffinityMask(GetCurrentProcess(), last), "the game is held to some of the processors");
        ours = last;
    }
    for (ULONG at = 0; at < length; at += ((SYSTEM_CPU_SET_INFORMATION *)(bytes + at))->Size) { auto &c = ((SYSTEM_CPU_SET_INFORMATION *)(bytes + at))->CpuSet; if (ours >> c.LogicalProcessorIndex & 1) sets.push_back({c.Id, c.LogicalProcessorIndex, c.CoreIndex}); }
    auto pin = [&](int which) {
        GetProcessAffinityMask(GetCurrentProcess(), &ours, &all);
        std::vector<uint8_t> usable;
        for (auto &s : sets) if (ours >> s.processor & 1) usable.push_back(s.processor);
        uint8_t processor = usable[(usable.size() - 1) * (size_t)which / 2];
        return SetThreadAffinityMask(GetCurrentThread(), 1ull << processor) ? (int)processor : -1;
    };
    check(r.attach(), "ready");
    replace_import(r.module, "SetThreadSelectedCpuSets", select_seen, real_select);
    bool kept = true, moved = true;
    int on_the_core = 0;
    for (int which = 0; which < 3; which++) {
        int processor = -1;
        wait_until([&] { return (processor = pin(which)) >= 0; });
        uint8_t core = 0;
        for (auto &s : sets) if (s.processor == processor) core = s.core;
        for (int i = 0; i < 5; i++) {
            play_hour();
            r.settle();
            for (auto &s : sets) on_the_core += s.processor == r.look().reader_ran_on && s.core == core;
        }
        size_t others = 0;
        for (auto &s : sets) others += s.core != core;
        for (ULONG id : asked_for) for (auto &s : sets) kept &= s.id != id || s.core != core;
        moved &= asked_for.size() == others;
        if (!kept || asked_for.size() != others) printf("INFO pinned to %d, now on %lu of core %u; the reader asked for %zu sets, %zu are of other cores\n", processor, GetCurrentProcessorNumber(), core, asked_for.size(), others);
    }
    std::vector<uint8_t> cores_seen;
    for (auto &s : sets) if (std::find(cores_seen.begin(), cores_seen.end(), s.core) == cores_seen.end()) cores_seen.push_back(s.core);
    check(has(r.file(L"progress"), (" cores=" + std::to_string(cores_seen.size()) + "\n").c_str()), "the crew knows how many cores there are: %zu", cores_seen.size());
    size_t may = (std::min)(sets.size() > 3 ? sets.size() - 2 : 1, (std::max)(cores_seen.size() - 1, (size_t)4)), beside_it = (std::min)(may, cores_seen.size() > 3 ? cores_seen.size() - 2 : 1);
    std::string crews = "crews readers=" + std::to_string(may) + " beside=" + std::to_string(beside_it) + " ";
    check(has(r.file(L"progress"), crews.c_str()), "the crew is as large as on a computer with these %zu processors: %s", sets.size(), crews.c_str());
    check(kept && moved, "the reader is kept off both halves of the core that the game's thread runs on, wherever that goes");
    int not_followed = 0;
    std::thread([&] {
        for (auto &left_out : sets) {
            std::vector<ULONG> others;
            for (auto &s : sets) if (s.id != left_out.id) others.push_back(s.id);
            SetThreadSelectedCpuSets(GetCurrentThread(), others.data(), (ULONG)others.size());
            for (ULONGLONG until = GetTickCount64() + 20; GetTickCount64() < until; Sleep(0)) if (GetCurrentProcessorNumber() == left_out.processor) { not_followed++; break; }
        }
    }).join();
    if (not_followed) printf("NOT RUN whether the reader runs elsewhere: nobody follows cpu sets here (%d of 15 hours were read on that core)\n", on_the_core);
    else check(on_the_core == 0, "and it did run elsewhere: %d of 15 hours were read on that core", on_the_core);
    wait_until([&] { GetProcessAffinityMask(GetCurrentProcess(), &ours, &all); return SetThreadAffinityMask(GetCurrentThread(), ours) != 0; });
    {
        Crowd crowd(4);
        Player player;
        player.play(200);
    }
    r.settle();
    check(wait_until([&] { return r.look().reader_priority == THREAD_PRIORITY_HIGHEST; }, 5000), "a reader that has nothing to do stands two steps above the game, so that it has a processor as soon as it is needed");
    Sleep(1100);
    std::string status = r.status();
    unsigned long long away = 0, beside = 0;
    const char *at = strstr(status.c_str(), "\"beside\":");
    bool read = at && sscanf(at, "\"beside\":%llu,\"beside_off_game_core\":%llu", &beside, &away) == 2;
    check(read && away <= beside && (not_followed || away * 10 >= beside * 9) && beside > 20 && has(status, "\"off_game_core_failures\":0"), "the status counts those that ended on another core: %llu of %llu captures", away, beside);
    unsigned long long threads = 0, width = 1;
    at = strstr(status.c_str(), "\"crews\":{\"readers\":{");
    read = at && sscanf(at, "\"crews\":{\"readers\":{\"threads\":%llu,\"width\":%llu", &threads, &width) == 2;
    check(read && threads > 0 && width == 0, "once an hour is read, the crew that helped to read it rests: %llu of its %llu threads take part", width, threads);
    unsigned long long readings = 0, waking = 0, steps[5] = {}, shut = 0, sum = 0;
    at = strstr(status.c_str(), "\"gate\":{");
    read = at && sscanf(at, "\"gate\":{\"readings\":%llu,\"all\":{\"waking_ns\":%llu,\"writers_ns\":%llu,\"notes_ns\":%llu,\"events_ns\":%llu,\"looking_ns\":%llu,\"reading_ns\":%llu", &readings, &waking, &steps[0], &steps[1], &steps[2], &steps[3], &steps[4]) == 7;
    for (auto step : steps) sum += step;
    at = strstr(status.c_str(), "\"beside_ns\":");
    read = read && at && sscanf(at, "\"beside_ns\":%llu", &shut) == 1;
    check(read && readings == beside && sum <= shut && sum * 10 >= shut * 9, "the steps of the readings make up the time that the gate was shut: %llu of %llu ns in %llu readings", sum, shut, readings);
    at = strstr(status.c_str(), "\"reader_stack\":");
    unsigned long long stack = 0;
    read = at && sscanf(at, "\"reader_stack\":%llu", &stack) == 1;
    check(read && stack > 4096 && stack < (16 << 20), "and the status says how much of its stack the reader has used: %llu bytes", stack);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}
static std::vector<const uint64_t *> find_counters() {
    static const uint8_t code[] = {0x48, 0x8b, 0x01, 0xf0, 0x48, 0xff, 0x05};
    std::vector<const uint64_t *> found;
    MEMORY_BASIC_INFORMATION m;
    for (uint8_t *at = nullptr; VirtualQuery(at, &m, sizeof m); at = (uint8_t *)m.BaseAddress + m.RegionSize)
        if (m.State == MEM_COMMIT && m.Type == MEM_PRIVATE && m.Protect == PAGE_EXECUTE_READ && !memcmp(m.BaseAddress, code, sizeof code)) found.push_back((const uint64_t *)((uint8_t *)m.BaseAddress + 4096 + 8));
    return found;
}
static void throw_some(int times) { for (int i = 0; i < times; i++) try { throw Refused{i}; } catch (const Refused &) {} }
static void exceptions() {
    Recorder r(dll, folder);
    throw_some(50);
    check(r.attach(), "ready");
    std::thread other([&] { throw_some(300); });
    throw_some(200);
    other.join();
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check(has(r.status(), "\"cpp_exceptions\":500,"), "the status counts the game's own exceptions while hooks stood, 500 of them, though none came near a hook");
    check_left(r, nullptr);
    bool left = true;
    std::atomic<bool> stop{false};
    std::vector<std::thread> throwers;
    for (int t = 0; t < 4; t++) throwers.emplace_back([&] { while (!stop) throw_some(10); });
    for (int i = 0; i < 15 && left; i++) left &= r.attach() && r.leave();
    stop = true;
    for (auto &t : throwers) t.join();
    check(left, "15 times ready and gone while four threads threw all the time");
    std::vector<uint64_t> counted;
    auto counters = find_counters();
    for (auto c : counters) counted.push_back(*c);
    throw_some(50);
    size_t counting = 0;
    for (size_t i = 0; i < counters.size(); i++) counting += *counters[i] != counted[i];
    check(counters.size() == 16 && counting == 0, "none of the %zu counters that stay in the game is still asked: %zu are", counters.size(), counting);
    check_game();
}

static void broken_off(Place place, What what = TRAP, const char *words = "trap") {
    Recorder r(dll, folder);
    Player player;
    Crowd crowd(2);
    check(r.attach() && r.reads(), "ready");
    player.play(30);
    wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() >= 25; }, 30000);
    r.rehearse(place, what, 1);
    if (place == AT_HELD) SetEvent(r.detach);
    check(wait_until([&] { return r.reached(place) != 0; }), "it happens");
    uint64_t before = player.hours, calls[] = {crowd.calls[0], crowd.calls[1]};
    bool plays = wait_until([&] { return player.hours > before + 50; }, 60000);
    check(plays, "the game's own thread plays on");
    check(wait_until([&] { return crowd.calls[0] > calls[0] + 50 && crowd.calls[1] > calls[1] + 50; }, 60000), "so does each of its other threads");
    if (!plays) { printf("INFO the game hangs\n"); ExitProcess(1); }
    Crowd newcomer(1, 3);
    bool comes = wait_until([&] { return newcomer.calls[0] > 50; }, 60000);
    check(comes, "and so does a thread that comes to our hooks for the first time");
    if (!comes) { printf("INFO the game hangs\n"); ExitProcess(1); }
    newcomer.end();
    check(r.wait_done(), place == AT_HELD ? "`done` comes" : "`done` comes, without being called off");
    std::string status = r.status(), error = r.file(L"bin\\collector.error.txt"), resident = r.file(L"bin\\collector.resident.txt");
    check(has(status, "\"state\":\"pinned\"") && has(status, "\"drain_complete\":false") && has(error, words) && has(resident, "broke off in the middle of Blood"), "C alone tells the recorder what happened: %s", status.c_str());
    if (what == DEEP_IN_THE_HEAP) {
        auto image = (const uint8_t *)r.module;
        uint64_t size = ((const IMAGE_NT_HEADERS *)(image + ((const IMAGE_DOS_HEADER *)image)->e_lfanew))->OptionalHeader.SizeOfImage;
        size_t at = error.find(" at 0x");
        uint64_t where = at == std::string::npos ? UINT64_MAX : strtoull(error.c_str() + at + 6, nullptr, 16);
        check(where < size, "the stack ran over in our own code, before the heap took its lock: %s", error.c_str());
    }
    bool says_so = !r.file(L"history-requests\\detached").empty(), warns = has(r.file(L"progress"), " history_not_released");
    int open = open_files(r.replay);
    check(says_so != warns && !(says_so && open), "the recorder reads that every recording was let go of only when none is open: %s, %d open", says_so ? "it does" : "it doesn't", open);
    check(r.is_folder_free(), "the replay folder is free");
    crowd.end();
    player.end();
    Recording all = read_recording(r.replay);
    Verdict v = judge(all.sessions.at(0));
    check(all.whole && v.frames >= 25 && v.torn + v.stale + v.broken_hours == 0, "the %zu hours before it are whole and right", v.frames);
    check_game();
}

static void look_only() {
    Recorder r(dll, folder);
    for (int i = 0; i < 3; i++) play_hour();
    Recorder::Lies lies;
    lies.fault = "look";
    lies.ordinal = 5;
    r.prepare(lies);
    r.inject();
    check(!r.wait_ready(60000) && r.wait_gone(), "asked only to look, it leaves by itself");
    std::string why = r.file(L"bin\\collector.error.txt"), progress = r.file(L"progress"), clock = " clock " + std::to_string(game_world.hour) + "\n";
    check(has(why, ("looked on only, as asked: 0 of " + std::to_string(HOOKS) + " sites are not as expected").c_str()), "every site is as expected: %s", why.c_str());
    size_t readings = 0;
    for (size_t at = progress.find(clock); at != std::string::npos; at = progress.find(clock, at + 1)) readings++;
    check(readings == 5 && has(progress, " look hourly 0x") && !has(progress, " install "), "it read the clock %zu times, and no hook was made", readings);
    check(original.same(), "the game has its own code");
    strcpy_s(game_missing, "levy");
    r.prepare(lies);
    r.inject();
    check(!r.wait_ready(60000) && r.wait_gone() && has(r.file(L"progress"), " look levy failed: the game has no levy") && has(r.file(L"bin\\collector.error.txt"), "1 of "), "a site that isn't as expected is told by name");
    game_missing[0] = 0;
    check_game();
}
static void paused(bool reader) {
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    for (int i = 0; i < 3; i++) play_hour();
    Recorder::Lies lies;
    if (!reader) { lies.fault = "acquisition"; lies.ordinal = 2; }
    check(r.attach(lies) && r.reads(), "ready");
    int32_t came = game_world.hour;
    Commands idle{[] {}, 1};
    auto wait = [&] { for (int i = 0; i < 200; i++) { play_batch(&idle); r.settle(); } };
    wait();
    check(r.leave(), "called off without an hour played, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.frames.size() == 1 && s.frames[0].loaded && s.frames[0].hour == came && s.frames[0].placement == (reader ? 1u : 0u) && s.frames[0].changed.size() == ROWS, "a paused game has one frame, of the hour it stands at, and that has every row: %zu frames", s.frames.size());
    check(v.torn + v.stale + v.broken_hours + v.numbers == 0 && s.hours == 0 && s.lost == 0, "all in it is right, and no hour ended or is lost");
    Recorder again(dll, folder + std::wstring(L"\\again"));
    truth.hours.clear();
    note_hour();
    check(again.attach(lies) && again.reads(), "ready again");
    wait();
    for (int i = 0; i < 3; i++) { play_hour(); again.settle(); }
    wait();
    check(again.leave(), "called off, done and gone");
    s = read_recording(again.replay).sessions.at(0);
    v = judge(s);
    bool each = s.frames.size() == 4;
    for (size_t i = 0; each && i < 4; i++) each = s.frames[i].hour == came + (int32_t)i && s.frames[i].loaded == (i == 0);
    check(each && s.hours == 3 && s.lost == 0 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "played on, each hour comes once behind it, and the first world isn't read again: %zu frames, %llu hours", s.frames.size(), s.hours);
    check_game();
}
static void foreign() {
    // A finished DLL has the hooks of the real game, also the one that can fail on purpose.
    has_every_unit = true;
    Recorder r(dll, folder);
    for (int i = 0; i < 3; i++) play_hour();
    r.prepare({});
    r.inject();
    check(!r.wait_ready(120000) && r.wait_gone(), "the finished DLL refuses a program that isn't the game, and leaves by itself");
    std::string why = r.file(L"bin\\collector.error.txt"), progress = r.file(L"progress");
    check(has(why, "campaign clock: no located code references it") && !has(progress, " install "), "it says what it misses, and made no hook: %s", why.c_str());
    check(has(progress, " sites_located verified=0 ") && has(progress, " done\n"), "it looked for each site in the running program and found none");
    check(original.same() && wait_until([&] { return !stray_threads(); }) && r.is_folder_free(), "the program has its own code, no thread of ours is left, and the replay folder is free");
    for (int i = 0; i < 10; i++) play_hour();
    check_game();
}
static void trap_hour() {
    Recorder r(dll, folder);
    Recorder::Lies lies;
    lies.fault = "hour";
    lies.ordinal = 50;
    check(r.attach(lies), "ready");
    for (int i = 0; i < 49; i++) { play_hour(); r.settle(); }
    check(!r.has_stopped(), "49 hours are nothing special");
    int32_t before = game_world.hour;
    for (int i = 0; i < 31; i++) { play_hour(); r.settle(); }
    r.settle_status(); r.settle_status();
    std::string status = r.status();
    check(!r.has_stopped() && has(status, "\"readings_broken\":1") && has(status, "\"error\":null"), "the 50th traps, and the recording goes on");
    check(r.leave(), "called off, done and gone");
    check(original.same(), "the game has its own code back");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s, true);
    check(s.lost == 1 && v.lost == 1 && s.frames.back().hour == game_world.hour && s.stopped == 0, "the 50th is the one hour that is missing: %zu frames, %llu lost", v.frames, s.lost);
    check(std::none_of(s.frames.begin(), s.frames.end(), [&](const Frame &f) { return f.hour == before + 1; }), "and it is named");
    check_session(s, v, 0);
    check_game();
}

static void idle(const Recorder &r, int times) {
    Commands nothing{[] {}, 1};
    for (int i = 0; i < times; i++) { play_batch(&nothing); r.settle(); }
}
static size_t count_doubles(const Session &s) {
    std::map<int32_t, int> seen;
    size_t twice = 0;
    for (auto &f : s.frames) twice += seen[f.hour]++ != 0;
    return twice;
}

static void blind() {
    Country *countries = game_world.countries, *nowhere = (Country *)0x10000;
    game_world.wants_loads = 1;
    for (int i = 0; i < 3; i++) play_hour();
    int32_t came = game_world.hour;
    auto begin = [&](Recorder &r) {
        truth.hours.clear();
        note_hour();
        game_world.countries = nowhere;
        check(r.attach() && r.reads(), "ready although the game's world can't be read yet");
        idle(r, 10);
    };
    {
        Recorder r(dll, folder);
        begin(r);
        check(r.leave(), "called off without an hour played, done and gone");
        game_world.countries = countries;
        check_left(r, "the world of the game: it couldn't be read, so nothing is recorded");
        Session s = read_recording(r.replay).sessions.at(0);
        check(s.frames.empty() && s.hours == 0 && s.lost == 0 && s.worlds_unread == 1 && s.stopped != 0, "the recording says that a world is missing: %zu frames, %llu worlds unread", s.frames.size(), s.worlds_unread);
        check(has(r.status(), "\"worlds_unread\":1,") && has(r.file(L"progress"), " unread_worlds_lost 1\n"), "so do the status and the steps");
    }
    {
        Recorder r(dll, folder + L"\\late");
        begin(r);
        game_world.countries = countries;
        idle(r, 10);
        check(wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() == 1; }, 5000), "as soon as it can be read the next batch return reads it, though nobody plays on");
        for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
        check(r.leave(), "called off, done and gone");
        check_left(r, nullptr);
        Session s = read_recording(r.replay).sessions.at(0);
        Verdict v = judge(s);
        check(s.frames.size() == 4 && s.frames[0].loaded && s.frames[0].hour == came && s.frames[0].changed.size() == ROWS, "it is read whole, and once: %zu frames", s.frames.size());
        check(s.hours == 3 && s.lost == 0 && s.worlds_unread == 0 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "nothing is missing then");
    }
    {
        Recorder r(dll, folder + L"\\played");
        begin(r);
        Commands sees{[&] { game_world.countries = countries; }, 0};
        Commands batch{[&] { game_hourly(&game_world, &sees); note_hour(); }, 1};
        play_batch(&batch);
        r.settle();
        for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
        check(r.leave(), "called off, done and gone");
        check_left(r, nullptr);
        Session s = read_recording(r.replay).sessions.at(0);
        Verdict v = judge(s);
        check(v.frames == 4 && !v.loaded && s.hours == 4 && s.lost == 0 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "once hours are played, each of %llu is there", s.hours);
        check(s.worlds_unread == 1 && has(r.status(), "\"worlds_unread\":1,"), "and the world before them is counted as unread");
    }
    check_game();
}

static void first_frame() {
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    for (int i = 0; i < 3; i++) play_hour();
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 40; i++) strike(0, truth.struck[0] + 1);
    for (const char *name : {"9/1 first", "9/2 second"}) game_rename(&game_world.countries[4], name, strlen(name));
    r.rehearse(AT_FRAME, TRAP, 1);
    idle(r, 1);
    check(r.reached(AT_FRAME) != 0, "the first frame found no memory");
    idle(r, 1);
    for (int i = 0; i < 2; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t told = s.frames.empty() ? 0 : s.frames[0].events.size(), names = s.frames.empty() ? 0 : s.frames[0].names.size();
    check(told == 42 && names == 2 && v.numbers + v.holes == 0, "the next one has all that happened until then: %zu events and %zu names, %zu numbers missing", told, names, v.numbers);
    check(s.frames.size() == 3 && s.frames[0].loaded && s.lost == 0 && s.worlds_unread == 0 && v.torn + v.stale + v.broken_hours == 0, "and the world itself: %zu frames", s.frames.size());
    check_game();
}

static void double_world() {
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    for (int i = 0; i < 3; i++) play_hour();
    check(r.attach() && r.reads(), "ready");
    std::atomic<bool> sits{false}, go{false};
    std::thread other([&] {
        Commands nothing{[] {}, 0};
        Commands batch{[&] { sits = true; while (!go) Sleep(1); game_hourly(&game_world, &nothing); note_hour(); }, 1};
        play_batch(&batch);
    });
    while (!sits) Sleep(1);
    // The batch goes on only below, and nobody can read inside it. The writer may come a little later.
    check(wait_until([&] { return read_recording(r.replay).sessions.at(0).frames.size() == 1; }), "the world we came into is read before the first batch begins");
    Commands nothing{[] {}, 1};
    play_batch(&nothing);
    go = true;
    other.join();
    r.settle();
    idle(r, 3);
    for (int i = 0; i < 2; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t twice = count_doubles(s), impossible = 0;
    for (auto &f : s.frames) impossible += f.lost_before > s.hours;
    check(twice == 0 && impossible == 0, "no hour is recorded twice, and none claims lost hours that never were: %zu and %zu of %zu", twice, impossible, s.frames.size());
    check(s.hours == 3 && s.lost == 0 && v.frames == 3 && v.torn + v.stale + v.broken_hours + v.numbers == 0, "the hour that ended meanwhile is read as an hour: %zu of %llu", v.frames, s.hours);
    check_game();
}

static bool last_hour_in_time(const std::wstring &where) {
    Recorder r(dll, where);
    truth.hours.clear();
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    std::atomic<bool> inside{false}, go{false};
    std::thread game([&] {
        Commands waits{[&] { inside = true; while (!go) Sleep(1); strike(0, truth.struck[0] + 1); }, 0};
        Commands batch{[&] { game_hourly(&game_world, &waits); note_hour(); }, 1};
        play_batch(&batch);
    });
    while (!inside) Sleep(1);
    ULONGLONG since = GetTickCount64();
    SetEvent(r.detach);
    check(wait_until([&] { return has(r.file(L"progress"), " hourly_restored 1\n"); }), "called off in the middle of an update");
    Sleep(50);
    go = true;
    game.join();
    bool in_time = GetTickCount64() - since < 700;
    check(r.wait_done() && r.wait_gone(), "done and gone");
    if (!in_time) { printf("NOTE the test itself was too slow, once more\n"); return false; }
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.lost == 0 && s.hours == 11 && !s.frames.empty() && s.frames.back().hour == game_world.hour, "the hour that was under way is recorded: %zu of %llu, %llu lost", v.frames, s.hours, s.lost);
    check(!s.frames.empty() && !s.frames.back().events.empty() && has(r.file(L"progress"), " final_hour_read 1\n"), "with what happened in it, and the steps say that it was read");
    check_session(s, v, 0);
    check_game();
    return true;
}
static void last_hour() {
    bool in_time = false;
    for (int turn = 0; turn < 10 && !in_time; turn++) in_time = last_hour_in_time(folder + L"\\" + std::to_wstring(turn));
    check(in_time, "one of the turns was fast enough to say something");
}

static void backlog() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    r.settle_status();
    r.rehearse(AT_WRITE, WAIT, 1);
    for (int i = 0; i < 30; i++) { play_hour(); r.settle(); }
    check(wait_until([&] { return r.reached(AT_WRITE) != 0; }), "the writer stands still, as on a busy disk");
    std::string status;
    wait_until([&] { status = r.status(); return has(status, "\"hours_waiting\":30,"); }, 10000);
    size_t at = status.find("\"hours\":");
    check(has(status, "\"hours\":5,\"dropped_frames\":0,") && has(status, "\"hours_waiting\":30,"), "hours that wait for it aren't lost, and the status tells them apart: %s", at == std::string::npos ? "" : status.substr(at, 40).c_str());
    r.rehearse(AT_WRITE, NOTHING, 0);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.hours == 35 && s.lost == 0 && has(r.status(), "\"hours\":35,\"dropped_frames\":0,"), "all %llu are recorded in the end", s.hours);
    check_session(s, v, 0);
    check_game();
}

static void opens_first() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_GATE, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_GATE) != 0; }), "the reader is about to read an hour");
    r.rehearse(AT_LOWERED, WAIT, 1);
    r.rehearse(AT_GATE, NOTHING, 0);
    check(wait_until([&] { return r.reached(AT_LOWERED) != 0; }), "it has read it, and is slow again");
    Look l = r.look();
    check(!l.gate && l.reader_priority == THREAD_PRIORITY_LOWEST, "the gate was open before it gave its priority up, so nobody waits for a slow reader");
    r.rehearse(AT_LOWERED, NOTHING, 0);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}

// A function that is only worth a word while the thread's own number says so, and a list that mostly doesn't grow: only a call in which it did, or whose list can't be read, may cost a way into Blood. Whoever gets there tells it.
static void idle_calls() {
    enum { CALLS = 5000, EACH = 100, ROOM = 60 };
    static const uint64_t names[ROOM] = {1};
    static Roll roll = {names, ROOM, 0}, torn = {names, 1, 2};
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_hour();
    r.settle();
    bool right = true;
    for (int i = 0; i < CALLS; i++) { uint32_t before = roll.count, more = i % EACH == 0; right &= game_enroll(&roll, more) == (before + more) * 3ull && game_quote(i) == i * 7ull; }
    game_enroll(&torn, 0);
    play_hour();
    r.settle();
    check(right, "the game's function answers what it did without us");
    check(r.leave(), "called off, done and gone");
    uint64_t told = 0, grew = 0, unread = 0, wrong = 0, last = 0;
    uint64_t quoted = 0, shut = 0;
    auto recording = read_recording(r.replay);
    for (auto &f : recording.sessions.at(0).frames) for (auto &e : f.events) {
        if (e.hook == QUOTE) { quoted++; shut += e.fields[0] != 1 || e.fields[3] != 2 || e.fields[2] != e.fields[1] * 7; }
        if (e.hook != ENROLL) continue;
        told++;
        if (!e.fields[0]) { unread++; continue; }
        grew += e.fields[1] == e.fields[0] + 1;
        wrong += (uint32_t)e.fields[0] != last || e.fields[0] >> 32 != 1 || e.fields[2] != (uint32_t)e.fields[1] * 3ull;
        last = (uint32_t)e.fields[1];
    }
    check(grew == CALLS / EACH && !wrong, "each of the %d calls in which the list grew is told, with its length before and behind: %llu, %llu of them wrong", CALLS / EACH, grew, wrong);
    check(unread == 1, "and so is the one whose list makes no sense: %llu", unread);
    check(told == CALLS / EACH + 1, "nobody was asked about the other %d: %llu told in all", CALLS - CALLS / EACH, told);
    check(quoted == CALLS / 2 && !shut, "what is asked for while the market is open is told, and nobody comes for the rest: %llu of %d, %llu while it was shut", quoted, CALLS, shut);
    std::string status = r.status();
    size_t at = status.find("\"hook_calls\":");
    uint64_t counted = at == std::string::npos ? 0 : strtoull(status.c_str() + at + 13, nullptr, 10);
    check(counted > CALLS + CALLS / 2 && counted < 2 * CALLS, "while it is shut the calls that only look go on without a frame of ours, so nobody counts them: %llu counted, and the game made more than %d", counted, 2 * CALLS);
    check_left(r, nullptr);
}

// What tells and writes beside the game goes below it, and comes up again whenever somebody needs it.
static void name_anew(Country *country) {
    static std::atomic<int> serial{0};
    char name[40];
    game_rename(country, name, (uint64_t)snprintf(name, sizeof name, "9/%d held up", ++serial));
}
// On a full computer nobody gives way for some hours (side.c): these go by, each told before the next one ends.
static bool gives_way_again(Recorder &r) {
    for (int i = 0; i < 40; i++) {
        uint64_t before = r.look().gave_way;
        play_hour();
        r.settle();
        if (r.look().gave_way > before) return true;
    }
    return false;
}
static void gives_way() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    uint64_t for_locks = r.look().raised_by_lock;
    for (int i = 0; i < 20; i++) { play_hour(); r.settle(); }
    for_locks = r.look().raised_by_lock - for_locks;
    check(gives_way_again(r), "an hour that is told in time gives way");
    check(for_locks == 0, "in twenty hours in which only our own threads wait for each other nobody is raised for that: %llu", for_locks);
    r.rehearse(AT_LOCKED_TELL, WAIT, 1);
    play_hour();
    check(wait_until([&] { return r.reached(AT_LOCKED_TELL) != 0; }), "an hour is told, and the list of names is held for it");
    Look before = r.look();
    check(before.gave_way >= 6 && before.reader_priority == THREAD_PRIORITY_LOWEST, "the thread that tells gives way to the game: priority %lld", before.reader_priority);
    check(before.spool_priority == THREAD_PRIORITY_LOWEST, "and so does the one that writes: priority %lld", before.spool_priority);
    std::atomic<bool> renamed{false};
    std::thread waiter([&] { name_anew(&game_world.countries[QUIET_ROW]); renamed = true; });
    check(wait_until([&] { return r.look().raised_by_lock > before.raised_by_lock; }, 400) && !renamed, "whoever waits for a lock raises the one that holds it");
    check(wait_until([&] { return r.look().reader_priority >= THREAD_PRIORITY_NORMAL; }, 400), "so it has its turn beside the game's threads");
    r.rehearse(AT_LOCKED_TELL, NOTHING, 0);
    waiter.join();
    r.settle();

    Look paused{};
    for (int i = 0; i < 9; i++) {
        gives_way_again(r);
        r.rehearse(AT_TELL, WAIT, 1);
        play_hour();
        wait_until([&] { return r.reached(AT_TELL) != 0; });
        paused = r.look();
        if (paused.reader_priority == THREAD_PRIORITY_LOWEST) break;
        r.rehearse(AT_TELL, NOTHING, 0);
        r.settle();
    }
    check(paused.reader_priority == THREAD_PRIORITY_LOWEST, "another hour is told, below the game");
    check(wait_until([&] { return r.look().raised_by_time > paused.raised_by_time && r.look().reader_priority >= THREAD_PRIORITY_NORMAL; }, 3000), "half a second later it is raised although no hour ends");
    r.rehearse(AT_TELL, NOTHING, 0);
    r.settle();

    r.rehearse(AT_TELL, WAIT, 1);
    play_hour();
    check(wait_until([&] { return r.reached(AT_TELL) != 0; }), "a third one is told");
    std::thread next([] { play_hour(); play_hour(); });
    check(wait_until([&] { return r.look().reader_priority == THREAD_PRIORITY_HIGHEST; }, 400), "the next hour's end finds the one before not told yet, and the reader goes before everybody");
    r.rehearse(AT_TELL, NOTHING, 0);
    next.join();
    r.settle();

    r.rehearse(AT_WRITE, WAIT, 1);
    play_hour();
    check(wait_until([&] { return r.reached(AT_WRITE) != 0; }), "the disk is busy");
    for (int i = 0; i < 12; i++) { play_hour(); wait_until([&] { return !r.look().telling && !r.look().unread; }, 1000); }
    Look behind = r.look();
    check(behind.hours_behind > 0 && behind.spool_priority == THREAD_PRIORITY_NORMAL, "the writer is behind and gives way no more: %llu hours, priority %lld", behind.hours_behind, behind.spool_priority);
    r.rehearse(AT_WRITE, NOTHING, 0);
    r.settle();
    uint64_t still_behind = 0;
    for (int i = 0; i < 40 && still_behind != r.look().hours_behind; i++) { still_behind = r.look().hours_behind; Sleep(20); play_hour(); r.settle(); }
    gives_way_again(r);
    r.rehearse(AT_TELL, WAIT, 1);
    play_hour();
    check(wait_until([&] { return r.reached(AT_TELL) != 0; }) && r.look().spool_priority == THREAD_PRIORITY_LOWEST, "once it has caught up it gives way again");
    r.rehearse(AT_TELL, NOTHING, 0);
    r.settle();

    // Two processors, and three times as many threads that never rest: whoever is below them has no turn.
    DWORD_PTR own = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &own, &all);
    DWORD_PTR first = own & (0 - own), two = first | ((own ^ first) & (0 - (own ^ first)));
    SetProcessAffinityMask(GetCurrentProcess(), two);
    std::atomic<bool> is_over{false};
    std::vector<std::thread> busy;
    for (int i = 0; i < 6; i++) busy.emplace_back([&] { while (!is_over) YieldProcessor(); });
    std::thread names([&] { while (!is_over) { name_anew(&game_world.countries[3]); Sleep(1); } });
    ULONGLONG longest = 0;
    for (int i = 0; i < 40; i++) { ULONGLONG since = GetTickCount64(); play_hour(); longest = max(longest, GetTickCount64() - since); }
    is_over = true;
    for (auto &t : busy) t.join();
    names.join();
    SetProcessAffinityMask(GetCurrentProcess(), own);
    check(longest < 2500, "on two processors that others fill no hour waits for a thread that gave way: the longest took %llu ms", longest);
    Look last = r.look();
    printf("INFO gave way %llu times; raised by the gate %llu, the next hour %llu, a lock %llu, time %llu\n", last.gave_way, last.raised_by_gate, last.raised_by_next_hour, last.raised_by_lock, last.raised_by_time);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.lost == 0, "no hour is lost of %llu", s.hours);
    check_session(s, judge(s), 0);
    check_game();
}

// What the writer has in hand while no hour waits: the world behind a load, and what it does behind an hour's record.
static void gives_way_paused() {
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    for (int i = 0; i < 3; i++) play_hour();
    check(r.attach() && r.reads(), "ready, and the game is paused");
    Commands idle{[] {}, 1};
    // It gave way before there was a record to write, so what counts is how long it stays there.
    auto is_raised = [&] { return r.look().gave_way > 0 && wait_until([&] { return r.look().spool_priority >= THREAD_PRIORITY_NORMAL; }, 3000); };
    r.rehearse(AT_WRITE, WAIT, 1);
    check(wait_until([&] { play_batch(&idle); return r.reached(AT_WRITE) != 0; }), "a paused game's first world is on its way to the file");
    check(is_raised(), "half a second later the writer stands beside the game's threads");
    printf("INFO its priority is %lld\n", r.look().spool_priority);
    // The world's own record is the first to be written, the hour's the second.
    r.rehearse(AT_WRITTEN, WAIT, 2);
    r.rehearse(AT_WRITE, NOTHING, 0);
    play_hour();
    check(wait_until([&] { return r.reached(AT_WRITTEN) != 0; }), "an hour's record is written, and the writer isn't done yet");
    check(is_raised(), "so it does there, although no hour waits any more");
    printf("INFO its priority is %lld\n", r.look().spool_priority);
    r.rehearse(AT_WRITTEN, NOTHING, 0);
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.frames.size() == 5 && s.frames[0].loaded && s.hours == 4 && s.lost == 0, "the world and the four hours behind it are there: %zu frames, %llu lost", s.frames.size(), s.lost);
    check_game();
}

static void still_inside() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    r.rehearse(AT_AFTER, WAIT, 1);
    std::thread late([] { strike(1, truth.struck[1] + 1); });
    check(wait_until([&] { return r.reached(AT_AFTER) != 0; }), "the game's function has returned, and our part behind it is under way");
    auto rehearse = r.rehearse;
    SetEvent(r.detach);
    bool gone = r.wait_gone(1500);
    check(!gone, "the DLL stays as long as a call is in its last steps");
    if (gone) { printf("INFO that thread has no code to go on in\n"); ExitProcess(1); }
    rehearse(AT_AFTER, NOTHING, 0);
    late.join();
    check(r.wait_done() && r.wait_gone(), "once it is through, the DLL leaves");
    check_left(r, nullptr);
    check_game();
}

static void witness_hour(bool reading) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 5; i++) { quiet_hour(); r.settle(); }
    if (reading) for (int i = 0; i < 5000; i++) strike(0, truth.struck[0] + 1);
    r.settle_status();
    refuse_all(r.module, 1);
    if (reading) quiet_hour(); else strike(0, truth.struck[0] + 1);
    check(r.wait_done(), "without memory it ends by itself");
    uint8_t phase = 0;
    int32_t hour = 0;
    std::string w = r.file(L"collector-failure.bin");
    bool told = witness_of(r, &phase) == 1, names = told && w[10] & 8;
    if (told) memcpy(&hour, w.data() + 84, sizeof hour);
    Session s = read_recording(r.replay).sessions.at(0);
    bool recorded = false;
    for (auto &f : s.frames) recorded |= f.hour == hour;
    if (reading && !names) printf("INFO the witness has the phase %u, %zu hours are recorded, and it was: %s", phase, s.frames.size(), r.file(L"collector-failure-detail.json").c_str());
    if (reading) check(names && hour == game_world.hour && !recorded && phase == 3, "the witness names the hour that was being read (%d), and that isn't recorded", hour);
    else check(told && !names && phase == 2 && s.frames.size() == 5, "a hook that found no memory names no hour, for the last one is recorded: phase %u, %zu frames", phase, s.frames.size());
}

static void trap_standing(bool looking) {
    Recorder r(dll, folder);
    auto crowd = looking ? nullptr : std::make_unique<Crowd>(2);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 20; i++) play_hour();
    r.settle();
    if (looking) r.rehearse(AT_RUNTIME, WAIT, TURNS + 2); else r.rehearse(AT_HELD, TRAP, 1);
    SetEvent(r.detach);
    if (looking) {
        wait_until([&] { return r.reached(AT_RUNTIME) != 0; });
        r.rehearse(AT_HELD, TRAP, 1);
        r.rehearse(AT_RUNTIME, NOTHING, 0);
    }
    check(r.wait_done(), "we trap while the whole game stands still, and `done` comes");
    for (int i = 0; i < 20; i++) play_hour();
    uint64_t before[] = {crowd ? crowd->calls[0].load() : 0, crowd ? crowd->calls[1].load() : 0};
    check(!crowd || wait_until([&] { return crowd->calls[0] > before[0] + 50 && crowd->calls[1] > before[1] + 50; }), "each thread of the game goes on");
    std::string resident = r.file(L"bin\\collector.resident.txt");
    check(has(r.status(), "\"state\":\"pinned\"") && has(resident, looking ? "the look at where the game's threads stand trapped" : "can't be taken out") && original.same() == looking, "it stays loaded and says why: %s", resident.c_str());
    check(has(r.file(L"progress"), " worker_panic while the game stood still panicked: ") && has(r.status(), "\"worker_panic\":\"while the game stood still"), "and names the trap");
    if (crowd) crowd->end();
    Recording all = read_recording(r.replay);
    Verdict v = judge(all.sessions.at(0));
    const Session &s = all.sessions[0];
    check(all.whole && s.ended && v.frames > 0 && v.torn + v.stale + v.holes + v.numbers + v.broken_hours == 0, "the %zu hours before it are whole and right: torn %zu, stale %zu, holes %zu, numbers %zu, hours %zu", v.frames, v.torn, v.stale, v.holes, v.numbers, v.broken_hours);
    check(s.hours >= 20 && s.hours == v.frames + s.lost, "each of %llu hours is a frame (%zu) or counted as lost (%llu)", s.hours, v.frames, s.lost);
    check_game();
}

static decltype(&VirtualProtect) real_protect;
static decltype(&GetTickCount64) real_ticks;
static std::atomic<const void *> stays_open;
static std::atomic<HANDLE> caught;
static std::atomic<bool> catches;
static std::atomic<int64_t> called;
static uint64_t ours_begin, ours_end;
static BOOL WINAPI poor_protect(LPVOID at, SIZE_T size, DWORD protection, PDWORD before) {
    if (at != stays_open || protection == PAGE_EXECUTE_READWRITE) return real_protect(at, size, protection, before);
    stays_open = nullptr;
    catches = caught != nullptr;
    SetLastError(ERROR_NOT_ENOUGH_MEMORY);
    return FALSE;
}
static ULONGLONG WINAPI catching_ticks() {
    for (HANDLE thread = caught; catches; SwitchToThread()) {
        CONTEXT c{};
        c.ContextFlags = CONTEXT_CONTROL;
        SuspendThread(thread);
        GetThreadContext(thread, &c);
        if (c.Rip >= ours_begin && c.Rip < ours_end && called > begun) { catches = false; break; }
        ResumeThread(thread);
    }
    return real_ticks();
}
static void attach_undone(Recorder &r, const void *site) {
    HANDLE lock = CreateFileW((r.replay + L"\\finalize.lock").c_str(), GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    r.prepare({});
    r.inject();
    wait_until([&] { return has(r.file(L"progress"), " sites_located "); });
    Sleep(50);
    MODULEINFO where{};
    GetModuleInformation(GetCurrentProcess(), r.module, &where, sizeof where);
    ours_begin = (uint64_t)r.module;
    ours_end = ours_begin + where.SizeOfImage;
    replace_import(r.module, "VirtualProtect", poor_protect, real_protect);
    replace_import(r.module, "GetTickCount64", catching_ticks, real_ticks);
    stays_open = site;
    CloseHandle(lock);
}
static void undone() {
    std::atomic<bool> stop{false};
    called = begun.load();
    std::thread striker([&] { for (uint64_t serial = 1; !stop; serial++) { called++; strike(1, serial); } });
    caught = striker.native_handle();
    {
        Recorder r(dll, folder);
        attach_undone(r, (void *)game_strike);
        check(r.wait_ready(), "ready although a page of the game didn't close behind a hook");
        check(!stays_open && !catches && original.same(STRIKE) && has(r.status(), "\"family\":\"strikes\",\"site\":\"strike\",\"stage\":\"publication\""), "its family is taken out again and stays out by name, while a call was on its way through it");
        int64_t before = begun;
        ResumeThread(caught);
        check(wait_until([&] { return begun > before + 1000; }), "that call goes on, and all that come after it");
        stop = true;
        striker.join();
        caught = nullptr;
        for (int i = 0; i < 10; i++) play_hour();
        check(r.leave(), "called off, done and gone");
        check_left(r, nullptr);
        MEMORY_BASIC_INFORMATION page{};
        VirtualQuery((void *)game_strike, &page, sizeof page);
        check(page.Protect == PAGE_EXECUTE_READ, "that page is closed again too (%lx)", page.Protect);
    }
    Recorder r(dll, folder + L"\\batch");
    truth.ends_with_update = true;
    truth.hours.clear();
    attach_undone(r, (void *)game_batch);
    check(r.wait_ready() && !stays_open && has(r.status(), "\"family\":\"command_batch\",\"site\":\"batch\",\"stage\":\"publication\""), "ready although that happened to the batch");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr, "unproven");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn + v.stale + v.broken_hours == 0 && v.frames >= 9 && v.held == v.frames, "all %zu captures held the game straight after the update", v.frames);
    check_game();
}

static double told_of(const std::string &status, const char *family, const char *field) {
    size_t at = status.find("\"" + std::string(family) + "\":{\"kind\":"), end = status.find('}', at);
    size_t value = at == std::string::npos ? at : status.find("\"" + std::string(field) + "\":", at);
    return value == std::string::npos || value > end ? -1 : atof(status.c_str() + value + strlen(field) + 3);
}
static void times() {
    constexpr uint64_t HOURS = 100, SPIN = 300, ASKED = 3 * 4096 + 1;
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    auto spin = [](ULONGLONG us) { for (ULONGLONG t = microseconds(); microseconds() - t < us;) YieldProcessor(); };
    Commands update{[&] { spin(SPIN); }, 0}, batch{[&] { game_hourly(&game_world, &update); note_hour(); }, 1};
    ULONGLONG began = microseconds();
    for (uint64_t i = 0; i < HOURS; i++) play_batch(&batch);
    for (uint64_t i = 0; i < ASKED; i++) forecast(i % ROWS);
    until_read(r);
    r.rehearse(AT_READ, WAIT, 1);
    play_batch(&batch);
    double hourly_most = (double)(microseconds() - began) * 1000;
    check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture holds the gate shut");
    std::thread writer([] { set_stock(5, 1, 0); });
    wait_until([&] { return r.look().waiting != 0; });
    Sleep(100);
    r.rehearse(AT_READ, NOTHING, 0);
    writer.join();
    r.settle();
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    auto told = [&](const char *family, const char *field) { return told_of(status, family, field); };
    double original = told("hourly", "estimated_original_ns"), ours = told("hourly", "estimated_detour_ns");
    check(told("hourly", "calls") == HOURS + 1 && told("hourly", "sampled_calls") == HOURS + 1, "every update is timed: %.0f of %.0f", told("hourly", "sampled_calls"), told("hourly", "calls"));
    check(original > (HOURS + 1) * SPIN * 990. && original < hourly_most * 1.01 && ours > 0 && ours < original, "the game's own work is told apart from ours: %.0f ns, ours %.0f", original, ours);
    double longest = told("hourly", "longest_detour_ns");
    check(longest <= ours * 1.01 && longest * (HOURS + 1) >= ours * 0.99, "the longest of them is told: %.0f ns of %.0f", longest, ours);
    check(told("forecasts", "calls") == ASKED && told("forecasts", "sampled_calls") == 3, "one call in 4,096 is timed: %.0f of %.0f", told("forecasts", "sampled_calls"), told("forecasts", "calls"));
    check(told("forecasts", "approximate_net_detour_ns") <= told("forecasts", "estimated_detour_ns"), "what the clock costs is taken off");
    double waited = atof(status.c_str() + status.find("\"writer_wait_ns\":") + 17), stocks = told("stocks", "estimated_detour_ns");
    check(told("stocks", "calls") == 1 && told("stocks", "capture_waits") == 1 && waited > 90e6 && stocks >= 0 && stocks < 50e6, "the wait is nobody's work: %.0f ns waited, ours %.0f", waited, stocks);
    check(has(status, "\"looks\":{\"kind\":\"tap\",") && has(status, "\"forts\":{\"kind\":\"mixed\",") && has(status, "\"strikes\":{\"kind\":\"detour\","), "each family says what kind of hooks it has");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}

constexpr uint32_t COLD_WRITERS = 4, COLD_STORES = 48, COLD_WORDS = 1 << 25, LONG_ENOUGH_TO_BE_READ = 2000;
struct Cold {
    std::vector<uint64_t> words = std::vector<uint64_t>(COLD_WORDS);
    void store(uint64_t &seed) {
        for (uint32_t i = 0; i < COLD_STORES; i++) { seed = seed * 6364136223846793005u + 1442695040888963407u; ((volatile uint64_t *)words.data())[seed >> 39] = seed; }
    }
};
static uint32_t broken_orders(Cold &cold) {
    constexpr uint32_t ROUNDS = 100000;
    alignas(64) static volatile LONG inside, gate, saw;
    alignas(64) static std::atomic<uint32_t> asked_round, answered;
    asked_round = answered = 0;
    std::thread writer([&] {
        uint64_t seed = 1;
        for (uint32_t r = 1; r <= ROUNDS; r++) {
            while (asked_round.load(std::memory_order_acquire) != r) YieldProcessor();
            cold.store(seed);
            inside = 1;
            std::atomic_signal_fence(std::memory_order_seq_cst);
            saw = gate;
            answered.store(r, std::memory_order_release);
        }
    });
    uint32_t broken = 0;
    for (uint32_t r = 1; r <= ROUNDS; r++) {
        inside = 0;
        gate = 0;
        std::atomic_thread_fence(std::memory_order_seq_cst);
        asked_round.store(r, std::memory_order_release);
        for (uint32_t i = r % 32; i; i--) YieldProcessor();
        InterlockedExchange(&gate, 1);
        FlushProcessWriteBuffers();
        LONG seen = inside;
        while (answered.load(std::memory_order_acquire) != r) YieldProcessor();
        broken += !seen && !saw;
    }
    writer.join();
    return broken;
}
static std::atomic<uint64_t> flushes_asked;
static decltype(&FlushProcessWriteBuffers) real_flush;
static VOID WINAPI empty_flush() { flushes_asked++; }
static void cold(bool is_empty) {
    const int hours = is_empty ? 6000 : 1500;
    Cold cold;
    uint32_t broken = is_empty ? 0 : broken_orders(cold);
    Recorder r(dll, folder);
    Recorder::Lies without_a_reader;
    without_a_reader.fault = "acquisition";
    without_a_reader.ordinal = 2;
    if (is_empty) hold_the_attach(r, [&] { replace_import(r.module, "FlushProcessWriteBuffers", empty_flush, real_flush); }, without_a_reader);
    check((is_empty ? r.wait_ready() : r.attach()) && r.reads(), is_empty ? "ready where a flush of the write buffers does nothing" : "ready");
    std::atomic<bool> stop{false};
    std::vector<std::thread> writers;
    for (uint32_t t = 0; t < COLD_WRITERS; t++) writers.emplace_back([&, t] { for (uint64_t seed = t + 2; !stop;) { cold.store(seed); set_stock(t, 1, LONG_ENOUGH_TO_BE_READ); } });
    for (int i = 0; i < hours; i++) { quiet_hour(); for (ULONGLONG since = GetTickCount64(); r.look().unread && GetTickCount64() - since < 20;) SwitchToThread(); }
    stop = true;
    for (auto &t : writers) t.join();
    r.settle_status();
    r.settle_status();
    bool fences = has(r.status(), "\"writers_fence\":true");
    if (is_empty) check(fences && flushes_asked > 0, "the collector has found that out, so each writer finishes his own stores");
    else check(fences || !broken, "where a flush leaves stores behind (%u of 100000 here) each writer finishes his own", broken);
    printf("NOTE each writer %s\n", fences ? "finishes his own stores" : "leaves that to the one who shuts the gate");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn == 0 && v.frames > (size_t)hours / 2, "nobody whose stores still waited for memory was overlooked: %zu torn values in %zu frames", v.torn, v.frames);
    check(v.stale + v.broken_hours == 0, "each value is that of its hour: %zu old, %zu of another", v.stale, v.broken_hours);
    check_game();
}

static std::wstring padded_folder(const std::wstring &base, size_t want_session_len) {
    std::wstring out = base;
    while (out.size() + 8 < want_session_len) {
        size_t need = want_session_len - (out.size() + 8);
        size_t seg = need > 40 ? 40 : (need > 1 ? need - 1 : 1);
        out += L"\\" + std::wstring(seg, L'd');
    }
    return out;
}
static void long_path() {
    for (size_t want : {240u, 248u}) {
        std::wstring deep = padded_folder(folder + L"\\p" + std::to_wstring(want), want);
        Recorder r(dll, deep);
        check(r.session.size() >= want, "plain session folder is %zu characters (wanted >= %zu)", r.session.size(), want);
        check(r.attach(), "plain %zu-char folder attaches and opens 270+ char files in long form", r.session.size());
        for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
        check(r.leave(), "plain %zu-char folder detaches cleanly", r.session.size());
        check_left(r, nullptr);
        Recording all = read_recording(r.replay);
        check(all.whole && !all.sessions.empty(), "plain %zu-char folder wrote a valid recording", r.session.size());
        if (!all.sessions.empty()) check_session(all.sessions.at(0), judge(all.sessions.at(0)), 0);
        Recorder::Lies bad;
        bad.witness = true;
        r.prepare(bad);
        r.inject();
        check(!r.wait_ready(60000) && r.wait_gone() && has(r.file(L"bin\\collector.error.txt"), "witness"), "plain %zu-char folder writes collector.error.txt on refusal", r.session.size());
    }
    Recorder rv(dll, folder + L"\\verbatim");
    Recorder::Lies verbatim;
    verbatim.verbatim = true;
    check(rv.attach(verbatim), "verbatim \\\\?\\ folder attaches");
    for (int i = 0; i < 10; i++) { play_hour(); rv.settle(); }
    check(rv.leave(), "verbatim \\\\?\\ folder detaches cleanly");
    check_left(rv, nullptr);
    Session sv = read_recording(rv.replay).sessions.at(0);
    check_session(sv, judge(sv), 0);
    check_game();
}

const std::vector<Scenario> more_scenarios = {
    {L"long-path", long_path},
    {L"cold", [] { cold(false); }}, {L"cold-unfelt", [] { cold(true); }},
    {L"times", times},
    {L"blind", blind}, {L"first-frame", first_frame}, {L"double-world", double_world}, {L"last-hour", last_hour}, {L"backlog", backlog}, {L"opens-first", opens_first}, {L"idle-calls", idle_calls}, {L"gives-way", gives_way}, {L"gives-way-paused", gives_way_paused}, {L"still-inside", still_inside}, {L"undone", undone},
    {L"witness-hook", [] { witness_hour(false); }}, {L"witness-reading", [] { witness_hour(true); }}, {L"trap-standing", [] { trap_standing(false); }}, {L"trap-look", [] { trap_standing(true); }},
    {L"foreign", foreign}, {L"paused", [] { paused(true); }}, {L"paused-held", [] { paused(false); }}, {L"look-only", look_only}, {L"trap-hour", trap_hour},
    {L"kinds", kinds}, {L"throw-call", [] { kinds_throw(DRILLED, "drill"); }}, {L"throw-table", [] { kinds_throw(REPAIRED, "repair"); }}, {L"inside-table", inside_table}, {L"stray", stray}, {L"straggler-tail", straggler_tail},
    {L"load", [] { load(true); }}, {L"load-unseen", [] { load(false); }}, {L"load-while-reading", load_while_reading},
    {L"refused-family", refused_family}, {L"refused-alone", refused_alone}, {L"busy-family", busy_family},
    {L"files", files}, {L"witness-slow", witness_slow}, {L"slow-finish", slow_finish}, {L"slow-answers", slow_answers}, {L"between", between}, {L"requests", requests}, {L"not-continued", not_continued}, {L"damaged-length", damaged_length},
    {L"cores", [] { cores(0); }}, {L"cores-four", [] { cores(4); }}, {L"exceptions", exceptions},
    {L"trap-nested", [] { broken_off(AT_NESTED); }}, {L"trap-nobody", [] { broken_off(AT_NOBODY); }},
    {L"bad-pointer-read", [] { broken_off(AT_READ, BAD_POINTER, "a fault of the processor, c0000005"); }}, {L"bad-pointer-hook", [] { broken_off(AT_BEFORE, BAD_POINTER, "a fault of the processor, c0000005"); }},
    {L"bad-pointer-part", [] { broken_off(AT_PART, BAD_POINTER, "a fault of the processor, c0000005"); }}, {L"too-deep-part", [] { broken_off(AT_PART, TOO_DEEP, "its stack ran over"); }},
    {L"bad-pointer-job", [] { broken_off(AT_JOB, BAD_POINTER, "a fault of the processor, c0000005"); }}, {L"too-deep-job", [] { broken_off(AT_JOB, TOO_DEEP, "its stack ran over"); }},
    {L"bad-pointer-held", [] { broken_off(AT_HELD, BAD_POINTER, "a fault of the processor, c0000005"); }}, {L"too-deep-held", [] { broken_off(AT_HELD, TOO_DEEP, "its stack ran over"); }},
    {L"bad-pointer-locked", [] { broken_off(AT_LOCKED_HOOK, BAD_POINTER, "a fault of the processor, c0000005"); }}, {L"too-deep-locked", [] { broken_off(AT_LOCKED_HOOK, TOO_DEEP, "its stack ran over"); }},
    {L"too-deep-heap", [] { broken_off(AT_BEFORE, DEEP_IN_THE_HEAP, "its stack ran over"); }},
    {L"too-deep-read", [] { broken_off(AT_READ, TOO_DEEP, "its stack ran over"); }}, {L"too-deep-hook", [] { broken_off(AT_BEFORE, TOO_DEEP, "its stack ran over"); }},
};
