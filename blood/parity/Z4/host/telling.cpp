#include "scenarios.h"

struct Other {
    std::atomic<bool> through{false};
    std::thread thread;
    explicit Other(std::function<void()> work) : thread([this, work] { work(); through = true; }) {}
    ~Other() { thread.join(); }
    bool gets_through(DWORD patience = 5000) const { return wait_until([&] { return through.load(); }, patience); }
};
static const Frame *frame_of(const Session &s, int32_t hour) {
    for (auto &f : s.frames) if (f.hour == hour && !f.loaded) return &f;
    return nullptr;
}
static int64_t stock_at(const Session &s, int32_t hour, uint32_t row) {
    int64_t stock = INT64_MIN;
    for (auto &f : s.frames) {
        for (auto &r : f.changed) if (r.row == row) stock = r.stock;
        if (f.hour == hour && !f.loaded) return stock;
    }
    return INT64_MIN;
}
static bool begins(Recorder &r) {
    bool ready = r.attach() && r.reads();
    for (int i = 0; ready && i < 3; i++) { play_hour(); r.settle(); }
    return ready;
}
static bool is_told(Recorder &r) { return wait_until([&] { return r.reached(AT_TELL) != 0; }, 30000); }
static int64_t quiet_stock() { return game_world.countries[QUIET_ROW].stock; }

static void writes() {
    Recorder r(dll, folder);
    check(begins(r), "ready");
    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    bool tells = is_told(r);
    int32_t hour = game_world.hour;
    int64_t before = quiet_stock();
    Look l = r.look();
    check(tells && l.telling && l.unread && !l.gate && l.reader_priority == THREAD_PRIORITY_NORMAL, "an hour is read and is told now: the gate is open, and the reader goes before nobody");
    {
        Other writer([] { set_stock(QUIET_ROW, 5000, 0); });
        check(writer.gets_through(), "a writer changes what was read while it is told");
        r.rehearse(AT_TELL, NOTHING, 0);
    }
    r.settle();
    quiet_hour();
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(stock_at(s, hour, QUIET_ROW) == before && stock_at(s, hour + 1, QUIET_ROW) == before + 5000, "the hour has the value that it ended with, and the next one the new value");
    const Frame *next = frame_of(s, hour + 1);
    check(next && next->carried && next->changed.size() == 1, "a mark told of that one, and nothing else was read again");
    check_session(s, judge(s), 0);
    check_game();
}

static void load_meanwhile() {
    constexpr uint64_t SAVE = 9;
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    check(begins(r), "ready");
    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    check(is_told(r), "an hour is read and is told now");
    int32_t hour = game_world.hour;
    int64_t before = quiet_stock();
    {
        Other loader([] { game_world_load(&game_world, SAVE); });
        check(loader.gets_through(), "a save is loaded meanwhile, and doesn't wait");
        r.rehearse(AT_TELL, NOTHING, 0);
    }
    r.settle();
    for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    const Frame *last = frame_of(s, hour);
    check(last && stock_at(s, hour, QUIET_ROW) == before, "the hour that was read before the load is recorded, with the values that it had");
    const Frame *first = last && last + 1 < s.frames.data() + s.frames.size() ? last + 1 : nullptr;
    size_t right = 0;
    if (first) for (auto &row : first->changed) right += row.stock == saved_stock(SAVE, row.row) && row.mirror == -row.stock;
    check(first && first->loaded && first->world > last->world && !first->carried && right == ROWS, "behind it comes the new world, whole and with nothing of the old one: %zu of %u rows", right, ROWS);
    size_t torn = 0, hours = 0;
    for (auto &f : s.frames) { hours += !f.loaded; for (auto &row : f.changed) torn += row.stock != -row.mirror; }
    check(torn == 0 && s.hours == hours && s.lost == 0 && s.lost_to_load == 0 && s.worlds_unread == 0, "no hour is lost, and no value is torn: %zu of %llu hours", hours, s.hours);
    check_game();
}

static void next_hour() {
    Recorder r(dll, folder);
    check(begins(r), "ready");
    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    check(is_told(r), "an hour is read and is told now");
    int32_t hour = game_world.hour;
    quiet_hour([] { strike(0, truth.struck[0] + 1); });
    Look l = r.look();
    check(!l.gate && l.telling && !l.waiting, "the next hour ends meanwhile, the game goes on, and nobody waits");
    r.rehearse(AT_TELL, NOTHING, 0);
    check(wait_until([&] { return !r.look().unread; }, 10000), "that one is read as soon as the first is told, though the game does nothing more");

    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    check(is_told(r), "a third is told now");
    quiet_hour([] { set_stock(QUIET_ROW, 100, 0); });
    int64_t before = quiet_stock();
    {
        Other player([] { quiet_hour([] { set_stock(QUIET_ROW, 7000, 0); }); });
        bool waits = wait_until([&] { Look now = r.look(); return now.waiting && now.reader_priority == THREAD_PRIORITY_ABOVE_NORMAL; }, 10000);
        check(waits && !player.through, "the update that would write over the fourth waits until the third is told, and has raised the reader");
        Other writer([] { set_stock(3, 1, 0); });
        check(writer.gets_through(), "nobody else has to wait");
        r.rehearse(AT_FRAME, WAIT, 2);
        r.rehearse(AT_TELL, NOTHING, 0);
        check(player.gets_through(), "it goes on once the fourth is read");
        check(wait_until([&] { return r.reached(AT_FRAME) != 0; }) && r.look().telling, "while that one is still told");
        r.rehearse(AT_FRAME, NOTHING, 0);
    }
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t there = 0;
    for (int32_t i = 0; i < 5; i++) there += frame_of(s, hour + i) != nullptr;
    check(there == 5 && s.lost == 0, "each of the five is recorded, and none is lost: %zu, %llu lost", there, s.lost);
    check(stock_at(s, hour + 3, QUIET_ROW) == before && stock_at(s, hour + 4, QUIET_ROW) == before + 7000, "with the values that each ended with");
    check_session(s, judge(s), 0);
    check_game();
}

static void without_a_reader() {
    Recorder r(dll, folder);
    Recorder::Lies lies;
    lies.fault = "acquisition";
    lies.ordinal = 2;
    check(r.attach(lies) && r.reads(), "ready without a reader");
    for (int i = 0; i < 3; i++) play_hour();
    r.rehearse(AT_TELL, WAIT, 1);
    bool raised = true;
    {
        Other game([&] { quiet_hour(); raised = GetThreadPriority(GetCurrentThread()) != THREAD_PRIORITY_NORMAL; });
        check(is_told(r) && !r.look().gate, "the game's own thread tells, with the gate open");
        {
            Other writer([] { set_stock(3, 1, 0); });
            check(writer.gets_through(), "no other thread waits for it");
        }
        SetEvent(r.detach);
        bool out = wait_until([] { return original.same(HOURLY); });
        check(out && WaitForSingleObject(r.done, 1500) == WAIT_TIMEOUT, "called off meanwhile, the recording waits for it");
        r.rehearse(AT_TELL, NOTHING, 0);
        check(game.gets_through() && !raised, "it goes on with its own priority");
    }
    check(r.wait_done() && r.wait_gone(), "done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.lost == 0 && !s.frames.empty() && s.frames.back().hour == game_world.hour, "the hour that was told then is recorded: %llu lost", s.lost);
    check_session(s, judge(s), 0);
    check_game();
}

static void world_without_a_reader() {
    constexpr uint64_t SAVE = 7;
    Recorder r(dll, folder);
    Recorder::Lies lies;
    lies.fault = "acquisition";
    lies.ordinal = 2;
    game_world.wants_loads = 1;
    check(r.attach(lies) && r.reads(), "ready without a reader");
    for (int i = 0; i < 3; i++) quiet_hour();
    game_world_load(&game_world, SAVE);
    for (int i = 0; i < 3; i++) quiet_hour();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t whole = 0, held = 0;
    for (auto &f : s.frames) { whole += f.loaded && f.world != s.frames[0].world && f.changed.size() == ROWS && f.changed[5].stock == saved_stock(SAVE, 5); held += !f.placement; }
    check(whole == 1 && s.worlds_unread == 0, "the game's thread reads a new world in the middle of its first update, and knows its own closing there");
    check(held == s.frames.size() && s.hours == 6 && s.lost == 0, "each hour is there: %llu, %llu lost", s.hours, s.lost);
    check_game();
}

static decltype(&SuspendThread) plain_suspend;
static const Recorder *telling;
enum GateWas { NOT_SEEN, OPEN, SHUT, TOO_LATE };
static std::atomic<int> gate_was;
static DWORD WINAPI suspend_behind_the_telling(HANDLE thread) {
    if (gate_was == NOT_SEEN) {
        gate_was = TOO_LATE;
        telling->rehearse(AT_TELL, NOTHING, 0);
        for (ULONGLONG from = microseconds(); telling->look().telling && microseconds() - from < 20000;) SwitchToThread();
        Look l = telling->look();
        if (!l.telling) gate_was = l.gate ? SHUT : OPEN;
    }
    return plain_suspend(thread);
}
static void stop_meanwhile() {
    for (int turn = 0; turn < 10; turn++) {
        Recorder r(dll, folder + L"\\" + std::to_wstring(turn));
        truth.hours.clear();
        telling = &r;
        gate_was = NOT_SEEN;
        check(begins(r), "ready");
        r.rehearse(AT_TELL, WAIT, 1);
        quiet_hour();
        check(is_told(r), "an hour is read and is told now");
        replace_import(r.module, "SuspendThread", suspend_behind_the_telling, plain_suspend);
        check(r.leave(), "called off meanwhile, done and gone");
        check_left(r, nullptr);
        Session s = read_recording(r.replay).sessions.at(0);
        check(s.lost == 0, "the hour is recorded");
        check_session(s, judge(s), 0);
        if (gate_was != TOO_LATE) break;
        printf("NOTE the test itself was too slow, once more\n");
    }
    check(gate_was == SHUT, "a gate that was shut for a stop meanwhile stays shut when the hour is told (%d)", gate_was.load());
    check_game();
}

static void images() {
    Recorder r(dll, folder);
    check(begins(r), "ready");
    quiet_hour();
    r.settle();
    r.rehearse(AT_READ, WAIT, 1);
    r.rehearse(AT_WAITS, ALWAYS, 0);
    quiet_hour();
    int32_t first = game_world.hour;
    check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture reads");
    {
        Other hook([] { forecast(7); });
        bool waits = wait_until([&] { Look l = r.look(); return l.waiting && l.reader_priority == THREAD_PRIORITY_ABOVE_NORMAL; }, 10000);
        check(waits && !hook.through, "a hook that doesn't wait at the gate knows of it, and can wait until it is over");
        r.rehearse(AT_TELL, WAIT, 1);
        r.rehearse(AT_READ, NOTHING, 0);
        check(hook.gets_through() && is_told(r), "it goes on while the hour is told");
    }
    forecast(8);
    r.rehearse(AT_TELL, NOTHING, 0);
    r.settle();
    {
        std::atomic<bool> there{false}, asked{false};
        std::function<void()> asks = [&] {
            there = true;
            wait_until([&] { return r.look().gate != 0; });
            forecast(9);
            asked = true;
        };
        Other slow([&] { stock_does = &asks; set_stock(3, 1, 0); });
        while (!there) Sleep(1);
        quiet_hour();
        check(slow.gets_through() && asked, "one inside a writer never waits: the capture waits for him");
    }
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    std::vector<uint64_t> closings;
    for (auto &f : s.frames) if (f.hour >= first) for (auto &e : f.events) if (e.hook == FORECAST) closings.push_back(e.fields[2]);
    std::string heard;
    for (uint64_t one : closings) heard += " " + std::to_string(one);
    check(closings.size() == 3 && closings[0] && !closings[1] && !closings[2], "it hears the number of the closing while somebody reads, and 0 while the hour is told or from inside a writer:%s", heard.c_str());
    check_session(s, judge(s), 0);
    check_game();
}

const std::vector<Scenario> telling_scenarios = {{L"tell-writes", writes}, {L"tell-load", load_meanwhile}, {L"tell-next", next_hour}, {L"tell-held", without_a_reader}, {L"held-load", world_without_a_reader}, {L"tell-stop", stop_meanwhile}, {L"images", images}};
