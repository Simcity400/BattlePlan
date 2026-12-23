/* What the collector's own place in the repository added to the proof: every kind of hook, another world, families that can't
 * be hooked, the files of the recorder of today, the reader's place among the processors, and a trap that Blood itself has no
 * way out of. */
#include "scenarios.h"
#include <algorithm>
#include <random>

extern "C" void game_enter_full_house(void *state), game_enter_full_house_odd(void *state);
struct Seen { uint64_t general[16], flags, spare, vectors[16][2]; };
static_assert(offsetof(Seen, vectors) == 144);
extern "C" void game_enter_passage(Seen *), game_enter_survey(Seen *);

/* ---- registers ---- */
/* As kinds.S reads and writes it: the registers in the processor's own order, RSP included. */
struct Registers { uint64_t general[16], flags, spare; uint64_t vectors[16][4]; };
struct State { Registers given, found; };
static_assert(offsetof(State, found) == 656);
constexpr uint64_t FLAGS = 0xed7;   /* carry, parity, adjust, zero, sign, direction and overflow */
/* Which of them differ behind the site: 1 general, 2 flags, 4 the lower halves of the vectors, 8 the upper halves. */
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
static bool has_wide() { return IsProcessorFeaturePresent(PF_AVX_INSTRUCTIONS_AVAILABLE); }

/* What the forts' hooks said, in the order of their numbers. */
static size_t count_missing_works(const Session &s, size_t from) {
    size_t at = from, wrong = 0;
    for (auto &f : s.frames) for (auto &e : f.events) {
        FortWork how;
        switch (e.hook) { case BUILD: how = BUILT; break; case RAZE: how = RAZED; break; case DRILL: how = DRILLED; break; case REPAIR: how = REPAIRED; break; default: continue; }
        if (at >= truth.works.size()) { wrong++; continue; }
        const Work &w = truth.works[at++];
        wrong += w.how != how || w.row != e.fields[0] || (uint64_t)w.amount != e.fields[1];
    }
    return wrong + (truth.works.size() - at);
}

/* Every kind of line in hooks.def at work: a call, a call through a table, a place in the middle, a prologue with unwind data,
 * and entries that jump on. Each sees every call once with the right arguments, marks the right row, and changes no register. */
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
    /* The same function at the same depth of the stack: even RSP is equal, and RCX is where we asked for it. */
    bare.general[1] = passed.general[1]; over.general[1] = surveyed.general[1];
    check(!memcmp(&bare, &passed, sizeof bare), "a function whose hook jumps on finds every register, the flags and XMM0 to XMM15 as its caller left them");
    check(!memcmp(&over, &surveyed, sizeof over), "so does one whose hook lies over the call");
    for (int i = 0; i < 3; i++) play_hour();
    /* What happens behind the last hour is in no frame. */
    quiet_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check_session(s, v, 0);
    size_t carried = 0, looks = 0, right = 0;
    for (auto &f : s.frames) {
        carried += f.forts_carried;
        for (auto &e : f.events) if (e.hook == FULL_HOUSE || e.hook == FULL_HOUSE_ODD) { looks++; right += e.fields[1] == 0x1111111111111111ull + 0x77 && (e.fields[2] & FLAGS) == FLAGS; }
    }
    check(v.stale == 0 && carried > 50, "each fort has its exact level in each hour, though %zu frames carried those without a mark", carried);
    check(count_missing_works(s, from) == 0 && truth.works.size() > from + 200, "each of %zu works is told once, in order, with its fort and amount", truth.works.size() - from);
    check(!has_wide() || (looks == 2 && right == 2), "a tap sees the game's registers: %zu of %zu", right, looks);
    for (int i = 0; i < 3; i++) play_hour();
    check_game();
}

/* The game throws through one of its calls that a hook lies over, plain or through a table. */
static void kinds_throw(FortWork how, const char *name) {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    int64_t before = game_world.forts[3].level;
    bool caught = false;
    size_t works = truth.works.size();
    Commands commands{[&] { try { fort_mood = THROW; build(how, 3, 5); } catch (const Refused &) { caught = true; } }, 1};
    game_batch(&commands);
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

/* Called off while a call through a table is under way. Our call there is a byte shorter than the game's, so the thread would
 * come back into the middle of an instruction if the game had its own again. */
static void inside_table() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    std::atomic<bool> there{false}, go{false};
    static std::function<void()> wait;
    wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread slow([&] { Commands commands{[&] { fort_does = &wait; build(REPAIRED, 4, 6); }, 1}; game_batch(&commands); });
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

/* A place in the middle of a function is said to lie within a hooked writer. Once it doesn't. */
static void stray() {
    Recorder r(dll, folder);
    check(r.attach(), "ready");
    for (int i = 0; i < 10; i++) play_hour();
    r.settle();
    build(BUILT, 2, 9);
    check(wait_until([&] { return r.has_stopped(); }, 3000), "a change that nobody sees the end of stops the recording");
    for (int i = 0; i < 5; i++) play_hour();
    check(r.leave(), "done and gone");
    check_left(r, "build: the game came here outside of every hooked writer");
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 4);
    check_game();
}

/* A writer that ends in a jump is off the stack while the function it jumped into still works for it. */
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

/* ---- another world ---- */
static bool shows(const std::vector<Row> &rows, uint64_t save, int64_t (*saved)(uint64_t, uint32_t)) {
    for (uint32_t i = 0; i < rows.size(); i++) if (rows[i].stock != saved(save, i) || rows[i].mirror != -rows[i].stock) return false;
    return true;
}
static int64_t nothing(uint64_t, uint32_t) { return 0; }
/* What the frames so far say of every row. */
struct Told {
    std::vector<Row> stocks = std::vector<Row>(ROWS), forts = std::vector<Row>(FORTS);
    void add(const Frame &f) { for (auto &row : f.changed) stocks.at(row.row) = row; for (auto &row : f.forts) forts.at(row.row) = row; }
};
/* A save is loaded, three times: each time while the hour that ended last is still unread, and each time it is the save of
 * that very hour. First the world is filled anew, then a tap sees it emptied, then it is deleted. `asks`: the reader wants to
 * see a world before its first update, as the Rust collector does. */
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
        wait_until([&] { return !r.look().gate; });
        go = true;
        slow.join();
        check(r.look().unread == 1, "turn %d: an hour ended that nobody has read", turn + 1);
        hours.push_back(game_world.hour);
        uint64_t save = (uint64_t)turn + 2;
        if (turn == 0) game_world_load(&game_world, save);
        if (turn == 1) game_enter_reset(&game_world);
        if (turn == 2) game_world_delete(&game_world);
        check(!r.look().unread, "turn %d: it went with its world", turn + 1);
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
        /* The worlds are the one we came into, the save 2, an empty one, and the save 4. */
        if (firsts == 1) right++;
        else if (firsts == 3) right += shows(told.stocks, 0, nothing) && shows(told.forts, 0, nothing);
        else right += shows(told.stocks, firsts == 2 ? 2 : 4, saved_stock) && shows(told.forts, firsts == 2 ? 2 : 4, saved_level);
    }
    check(old == 0, "no frame gives a new world out as the hour that was lost with the old one: %zu do", old);
    check(torn == 0 && firsts == 4 && right == 4, "the first frame of each of %zu worlds has all its values and none of the world before it: %zu do", firsts, right);
    check(whole == 4, "nothing is carried from one world into the next: %zu are whole", whole);
    check(loaded == (asks ? 4u : 0u) && (!asks || s.frames[0].hour == came), "%llu frames show a world before its first update", loaded);
    check(s.hours == frames + s.lost && s.lost == 3 && s.lost_to_load == 3 && lost == 3, "each of %llu hours is a frame (%llu) or lost, and the three lost ones are lost to a load", s.hours, frames);
    check(has(r.status(), "\"hours_lost_to_load\":3"), "the status says so too");
    check(mixed == 0, "each event says in which world it happened");
    check_game();
}

/* A save is loaded while a capture reads the old world. */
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

/* ---- families that can't be hooked ---- */
static void refused_family() {
    Recorder r(dll, folder);
    strcpy_s(game_missing, "levy");
    check(r.attach(), "ready although a function of the stocks isn't there");
    std::string progress = r.file(L"progress"), status = r.status();
    check(original.same(SET_STOCK) && original.same(GRANT) && original.same(LEVY) && original.same(RENAME) && !original.same(STRIKE) && !original.same(FORECAST), "its whole family stays out, and so do the names, which stand on it; the others stand");
    check(has(progress, "hook family stocks not installed: the game has no levy\n") && has(progress, "hook family names not installed: forwarder stocks not installed: the game has no levy\n"), "both are named, with the reason");
    check(has(status, "\"failed_hook_families\":[{\"family\":\"stocks\",\"site\":\"set_stock, grant, levy, tribute\",\"stage\":\"sentinel\",\"cause\":\"the game has no levy\",\"refusal\":\"hook family stocks not installed: the game has no levy\"},{\"family\":\"names\""), "in the status too, in the words of the Rust collector");
    /* Without a crowd: nobody sees the writers of this family any more, so only what the game's own thread does within its
     * batches can be read right. */
    for (int i = 0; i < 40; i++) { play_hour(); char name[] = "9/1 nobody hears this"; game_rename(&game_world.countries[4], name, sizeof name - 1); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t carried = 0, known = 0;
    for (auto &f : s.frames) { carried += f.forts_carried; known += f.knows_names; }
    check(v.torn + v.stale + v.holes + v.numbers + v.broken_hours == 0 && v.frames >= 39 && v.carried == 0, "its table is read whole at each of %zu hours, and is right: %zu old values", v.frames, v.stale);
    check(carried > 30 && v.events > 0, "the other table is still carried (%zu), and the other hooks report", carried);
    check(known == 0 && v.names == 0, "the recording says that nobody listened for names");
    /* A family that stands already goes again when one that it stands on can't be placed. */
    strcpy_s(game_missing, "survey");
    check(r.attach(), "ready although a function of the looks isn't there");
    check(original.same(FORECAST) && original.same(PASSAGE) && !original.same(SET_STOCK), "the forecasts, which stand on them, are taken out again");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    /* Without the batch's hook nobody sees when a batch is over. */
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
        bool refused = !r.wait_ready(8000) && r.wait_gone();
        std::string why = r.file(L"bin\\collector.error.txt");
        check(refused && has(why, "essential hook family not installed") && has(why, essential) && original.same(), "without %s nothing is recorded, and the game is as before: %s", essential, why.c_str());
    }
    check_game();
}
/* A family whose code can be hooked, but where a thread never leaves the bytes that change. */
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
    check(r.attach(), "ready although a thread stands in the way of one hook");
    check(original.same(FORECAST) && !original.same(STRIKE) && has(r.status(), "\"family\":\"forecasts\",\"site\":\"forecast\",\"stage\":\"publication\",\"cause\":\"the hooks can't be placed: a thread stayed in the way\""), "its family stays out by name, the others stand");
    SetThreadContext(thread, &there);
    ResumeThread(thread);
    stop = true;
    walker.join();
    /* Where the thread stood nobody could walk its stack, so it counted as one that might be writing. */
    check(wait_until([&] { return r.look().admitted != 0; }), "captures may begin");
    for (int i = 0; i < 10; i++) play_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

/* ---- what the recorder reads ---- */
static uint32_t crc32(const uint8_t *bytes, size_t length) {
    uint32_t crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
/* 0: as the recorder prepared it. 1: a failure that `TerminalWitness::decode` accepts. -1: neither. */
static int witness_of(const Recorder &r, uint8_t *phase) {
    std::string w = r.file(L"collector-failure.bin");
    if (w.size() != 256 || w.compare(0, 8, std::string("H4OOM\0\0\0", 8)) || w[8] != 1 || w[9]) return -1;
    uint32_t sum;
    memcpy(&sum, w.data() + 252, 4);
    if (sum != crc32((const uint8_t *)w.data(), 252)) return -1;
    *phase = (uint8_t)w[11];
    if (!w[11] && !w[12]) return w[10] || w[13] ? -1 : 0;
    return w[11] >= 1 && w[11] <= 16 && w[12] >= 1 && w[12] <= 5 && !(w[13] & ~7) ? 1 : -1;
}
/* Lets the command line of today's app end the session, as it would after a crash of its own. RUST_CLI names it. */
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
void refuse_all(HMODULE module, int64_t from);
static void files() {
    Recorder r(dll, folder);
    uint8_t phase = 0;
    check(r.attach(), "ready");
    std::string status = r.status();
    check(has(status, "{\"state\":\"recording\",\"session\":") && has(status, "\"build\":{\"recognised\":true,\"warning\":null,\"withheld\":[]}") && has(status, "\"sample_boundary\":\"after_hourly_update\"") && has(status, "\"worker_panic\":null"), "the status has the fields of the Rust collector");
    for (int i = 0; i < 30; i++) { play_hour(); r.settle(); }
    Sleep(1200);
    status = r.status();
    check(has(status, "\"hours\":30,\"dropped_frames\":0,") && has(status, "\"hourly\":{\"calls\":30,\"escaped\":0}"), "it counts the hours in the recording, and the calls of each family");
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
    for (const char *step : {" attach_started\n", " output_reserved\n", " history_loaded\n", " workers_started\n", " install worlds\n", " install hourly\n", " ready\n", " detach_requested\n", " hourly_restored 1\n", " final_hour_read 1\n", " acquisitions_quiet\n", " restored\n", " spool_finished\n", " released\n", " done\n"}) {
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
    /* Memory runs out: the witness says so, and today's app believes it. */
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

/* The earlier recording of the campaign can't be continued. That is told by name, and is no failure. */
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
    check(r.wait_done(5000) && r.wait_gone(), "it leaves by itself");
    check_left(r, nullptr);
    std::string told = r.file(L"not-continued.json");
    check(told == "{\"campaign\":\"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6\",\"reason\":\"another \\\"program\\\" wrote it\",\"new_file\":true}", "the campaign and the reason stand in the file, byte for byte as Rust writes them: %s", told.c_str());
    f = _wfopen((r.replay + L"\\proof.recording").c_str(), L"rb");
    fseek(f, 0, SEEK_END);
    check(ftell(f) == sizeof foreign, "nothing was written into a file that isn't ours");
    fclose(f);
    check_game();
}

/* Somebody or something changed a length in the middle of the recording. What lies behind it is not the rest of a crash. */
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
    bool refused = !r.wait_ready(5000);
    std::string why = r.file(L"bin\\collector.error.txt");
    if (!refused) r.leave();
    check(refused && has(why, "event numbers are unknown") && r.wait_gone(), "a damaged length is not taken for the end: %s", why.c_str());
    f = _wfopen(path.c_str(), L"rb");
    fseek(f, 0, SEEK_END);
    check(ftell(f) == size, "nothing was cut off or written over");
    fclose(f);
    check_game();
}

/* ---- the reader's place, and exceptions ---- */
static void cores() {
    Recorder r(dll, folder);
    ULONG length = 0;
    alignas(8) static uint8_t bytes[65536];
    GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, nullptr, 0);
    struct Set { uint32_t id; uint8_t processor, core; };
    std::vector<Set> sets;
    for (ULONG at = 0; at < length; at += ((SYSTEM_CPU_SET_INFORMATION *)(bytes + at))->Size) { auto &c = ((SYSTEM_CPU_SET_INFORMATION *)(bytes + at))->CpuSet; sets.push_back({c.Id, c.LogicalProcessorIndex, c.CoreIndex}); }
    check(r.attach(), "ready");
    bool kept = true, moved = true;
    for (uint8_t processor : {sets.front().processor, sets[sets.size() / 2].processor, sets.back().processor}) {
        uint8_t core = 0;
        for (auto &s : sets) if (s.processor == processor) core = s.core;
        SetThreadAffinityMask(GetCurrentThread(), 1ull << processor);
        for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
        Look l = r.look();
        size_t others = 0;
        for (auto &s : sets) others += s.core != core;
        for (uint32_t i = 0; i < l.reader_sets; i++) for (auto &s : sets) kept &= s.id != l.reader_set[i] || s.core != core;
        moved &= l.reader_sets == others;
    }
    check(kept && moved, "the reader is kept off both halves of the core that the game's thread runs on, wherever that goes");
    SetThreadAffinityMask(GetCurrentThread(), ~0ull >> (64 - sets.size()));
    {
        Crowd crowd(4);
        Player player;
        player.play(200);
    }
    r.settle();
    check(r.look().reader_priority == THREAD_PRIORITY_BELOW_NORMAL, "after 200 hours with threads that waited for it, the reader is slow again");
    Sleep(1100);
    std::string status = r.status();
    unsigned long long away = 0, beside = 0;
    const char *at = strstr(status.c_str(), "\"beside\":");
    bool read = at && sscanf(at, "\"beside\":%llu,\"beside_off_game_core\":%llu", &beside, &away) == 2;
    check(read && away >= beside && beside > 20 && has(status, "\"off_game_core_failures\":0"), "the status counts it: %llu of %llu captures", away, beside);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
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
    /* Exceptions all the time, also while the counter comes and goes. */
    bool left = true;
    std::atomic<bool> stop{false};
    std::vector<std::thread> throwers;
    for (int t = 0; t < 4; t++) throwers.emplace_back([&] { while (!stop) throw_some(10); });
    for (int i = 0; i < 15 && left; i++) left &= r.attach() && r.leave();
    stop = true;
    for (auto &t : throwers) t.join();
    check(left, "15 times ready and gone while four threads threw all the time");
    check_game();
}

/* ---- a trap that Blood has no way out of ---- */
/* It comes on a thread of the game, in a hook, while Blood already handles a trap; or on our reader, with nothing of ours around
 * it. Blood's runtime would end the process. */
static void broken_off(Place place) {
    Recorder r(dll, folder);
    Player player;
    Crowd crowd(2);
    check(r.attach(), "ready");
    player.play(30);
    r.rehearse(place, TRAP, 1);
    check(wait_until([&] { return r.reached(place) != 0; }), "it happens");
    uint64_t before = player.hours, calls = crowd.calls[0] + crowd.calls[1];
    bool plays = wait_until([&] { return player.hours > before + 50; }, 8000);
    check(plays, "the game's own thread plays on");
    check(wait_until([&] { return crowd.calls[0] + crowd.calls[1] > calls + 100; }, 8000), "so do its other threads");
    if (!plays) { printf("INFO the game hangs\n"); ExitProcess(1); }
    check(r.wait_done(), "`done` comes, without being called off");
    std::string status = r.status(), error = r.file(L"bin\\collector.error.txt"), resident = r.file(L"bin\\collector.resident.txt");
    check(has(status, "\"state\":\"pinned\"") && has(status, "\"drain_complete\":false") && has(error, "trap") && has(resident, "broke off in the middle of Blood"), "C alone tells the recorder what happened: %s", status.c_str());
    check(r.is_folder_free(), "the replay folder is free");
    crowd.end();
    player.end();
    Recording all = read_recording(r.replay);
    Verdict v = judge(all.sessions.at(0));
    check(all.whole && v.frames >= 25 && v.torn + v.stale + v.broken_hours == 0, "the %zu hours before it are whole and right", v.frames);
    check_game();
}

/* What the first two runs in the real game ask for, over the option of today's recorder: only to look, and a trap of ours in
 * the callback of the 50th hour. */
static void look_only() {
    Recorder r(dll, folder);
    for (int i = 0; i < 3; i++) play_hour();
    Recorder::Lies lies;
    lies.fault = "look";
    lies.ordinal = 5;
    r.prepare(lies);
    r.inject();
    check(!r.wait_ready(20000) && r.wait_gone(), "asked only to look, it leaves by itself");
    std::string why = r.file(L"bin\\collector.error.txt"), progress = r.file(L"progress"), clock = " clock " + std::to_string(game_world.hour) + "\n";
    check(has(why, ("looked on only, as asked: 0 of " + std::to_string(HOOKS) + " sites are not as expected").c_str()), "every site is as expected: %s", why.c_str());
    size_t readings = 0;
    for (size_t at = progress.find(clock); at != std::string::npos; at = progress.find(clock, at + 1)) readings++;
    check(readings == 5 && has(progress, " look hourly 0x") && !has(progress, " install "), "it read the clock %zu times, and no hook was made", readings);
    check(original.same(), "the game has its own code");
    strcpy_s(game_missing, "levy");
    r.prepare(lies);
    r.inject();
    check(!r.wait_ready(20000) && r.wait_gone() && has(r.file(L"progress"), " look levy failed: the game has no levy") && has(r.file(L"bin\\collector.error.txt"), "1 of "), "a site that isn't as expected is told by name");
    game_missing[0] = 0;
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
    for (int i = 0; i < 31; i++) play_hour();
    check(r.wait_done(), "the 50th ends the recording, without being called off");
    check(r.wait_gone(), "gone");
    std::string status = r.status(), error = r.file(L"bin\\collector.error.txt");
    check(has(error, "hourly") && has(error, "trap"), "the error says where: %s", error.c_str());
    check(original.same(), "the game has its own code back");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(!s.frames.empty() && s.frames.back().hour <= before + 1 && s.stopped == 1, "no hour after it is recorded: %zu frames", v.frames);
    check(v.torn + v.stale + v.broken_hours == 0 && s.hours == v.frames + s.lost, "each of %llu hours is a frame or counted as lost (%llu)", s.hours, s.lost);
    check_game();
}

const std::vector<Scenario> more_scenarios = {
    {L"look-only", look_only}, {L"trap-hour", trap_hour},
    {L"kinds", kinds}, {L"throw-call", [] { kinds_throw(DRILLED, "drill"); }}, {L"throw-table", [] { kinds_throw(REPAIRED, "repair"); }}, {L"inside-table", inside_table}, {L"stray", stray}, {L"straggler-tail", straggler_tail},
    {L"load", [] { load(true); }}, {L"load-unseen", [] { load(false); }}, {L"load-while-reading", load_while_reading},
    {L"refused-family", refused_family}, {L"busy-family", busy_family},
    {L"files", files}, {L"not-continued", not_continued}, {L"damaged-length", damaged_length},
    {L"cores", cores}, {L"exceptions", exceptions},
    {L"trap-nested", [] { broken_off(AT_NESTED); }}, {L"trap-nobody", [] { broken_off(AT_NOBODY); }},
};
