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

// A save every twelve hours at top speed, while the hour before is told for up to six milliseconds.
static void load_often() {
    constexpr int HOURS_HERE = 11801, BETWEEN = 12, LONGEST_US = 6000;
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    check(begins(r), "ready");
    std::atomic<bool> over{false};
    std::thread teller([&] {
        uint32_t some = 1;
        while (!over) {
            r.rehearse(AT_TELL, WAIT, 1);
            while (!over && !r.reached(AT_TELL)) SwitchToThread();
            some = some * 1103515245 + 12345;
            for (ULONGLONG since = microseconds(), most = some / 65536 % LONGEST_US; microseconds() - since < most;) SwitchToThread();
            r.rehearse(AT_TELL, NOTHING, 0);
            while (!over && r.look().telling) SwitchToThread();
        }
        r.rehearse(AT_TELL, NOTHING, 0);
    });
    uint64_t met = 0;
    for (int i = 1; i <= HOURS_HERE; i++) {
        quiet_hour();
        if (i % BETWEEN) continue;
        met += r.look().telling;
        truth.hours.clear();
        game_world_load(&game_world, (uint64_t)i % 5 + 2);
    }
    over = true;
    teller.join();
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    uint64_t hours = 0, torn = 0, before = 0;
    for (auto &f : s.frames) { hours += !f.loaded; before += f.lost_before; for (auto &row : f.changed) torn += row.stock != -row.mirror; }
    printf("INFO %llu of %d saves were loaded while an hour was told\n", met, HOURS_HERE / BETWEEN);
    check(met > 100, "saves are loaded while an older hour is told: %llu", met);
    check(s.hours == (uint64_t)HOURS_HERE + 3 && hours == s.hours && s.lost == 0 && s.lost_to_load == 0 && before == 0, "none of %llu hours is lost to them: %llu are frames, %llu lost, %llu to a load", s.hours, hours, s.lost, s.lost_to_load);
    check(torn == 0 && s.worlds_unread == 0, "no value is torn, and every world was read: %llu, %llu", torn, s.worlds_unread);
    std::string status = r.status();
    check(has(status, "\"hours_lost_to_load\":0") && has(status, "\"dropped_frames\":0"), "the status names no loss");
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
    {
        Other next([] { Commands more{[] { set_stock(QUIET_ROW, 3, 0); }, 1}; play_batch(&more); });
        bool waits = wait_until([&] { Look now = r.look(); return now.waiting && now.reader_priority == THREAD_PRIORITY_HIGHEST; }, 10000);
        check(waits && !next.through, "a batch that begins then waits, and has raised the reader: what it commands belongs to the hour after that one");
        check(Other([] { forecast(7); }).gets_through(), "who only looks doesn't wait");
        r.rehearse(AT_TOLD, WAIT, 1);
        r.rehearse(AT_TELL, NOTHING, 0);
        check(wait_until([&] { return r.reached(AT_TOLD) != 0; }) && !next.gets_through(200), "the reader loses its processor right behind the telling, and the batch still waits");
        r.rehearse(AT_TOLD, NOTHING, 0);
        check(next.gets_through(), "it goes on once that hour is read");
    }
    check(wait_until([&] { return !r.look().unread; }, 10000), "that one is read as soon as the first is told, though the game does nothing more");

    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    check(is_told(r), "a third is told now");
    int64_t before = 0;
    {
        Other player([&] {
            Commands nothing{[] {}, 0};
            Commands both{[&] {
                game_hourly(&game_world, &nothing);
                set_stock(QUIET_ROW, 100, 0);
                note_hour();
                before = quiet_stock();
                game_hourly(&game_world, &nothing);
                set_stock(QUIET_ROW, 7000, 0);
                note_hour();
            }, 1};
            play_batch(&both);
        });
        bool waits = wait_until([&] { Look now = r.look(); return now.waiting && now.reader_priority == THREAD_PRIORITY_HIGHEST; }, 10000);
        check(waits && !player.through, "the update that would write over the fourth waits until the third is told, and has raised the reader");
        Other writer([] { set_stock(3, 1, 0); });
        check(writer.gets_through(), "nobody else has to wait, for the batch of that hour isn't over");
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
    check(stock_at(s, hour + 1, QUIET_ROW) == stock_at(s, hour, QUIET_ROW) && stock_at(s, hour + 2, QUIET_ROW) == stock_at(s, hour, QUIET_ROW) + 3, "what the batch commanded stands in the hour after the one that waited");
    check(stock_at(s, hour + 3, QUIET_ROW) == before && stock_at(s, hour + 4, QUIET_ROW) == before + 7000, "with the values that each ended with");
    Verdict v = judge(s);
    check(v.late == 0, "and none has to say that it was read late");
    check_session(s, v, 0);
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

static void no_room_to_read() {
    Recorder r(dll, folder);
    Recorder::Lies lies;
    lies.fault = "acquisition";
    lies.ordinal = 2;
    check(r.attach(lies) && r.reads(), "ready without a reader");
    for (int i = 0; i < 3; i++) play_hour();
    r.rehearse(AT_STACK, ALWAYS, 0);
    for (int i = 0; i < 5; i++) play_hour();
    check(r.wait_done() && r.wait_gone(), "where the game's thread has too little of its stack left the recording ends, and the game plays on");
    check(has(r.file(L"bin\\collector.error.txt"), "too little left of its stack"), "and it says why: %s", r.file(L"bin\\collector.error.txt").c_str());
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.frames.size() >= 3, "the hours before it are recorded: %zu", s.frames.size());
    check_session(s, judge(s), 4);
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
        bool waits = wait_until([&] { Look l = r.look(); return l.waiting && l.reader_priority == THREAD_PRIORITY_HIGHEST; }, 10000);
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

static double ms_of(const std::function<void()> &work) { ULONGLONG from = microseconds(); work(); return (double)(microseconds() - from) / 1000; }
static void change_quietly() { set_stock(QUIET_ROW, 10, 0); enlist(QUIET_ROW, 1); }
static void two_updates_in_a_batch() {
    Commands nothing{[] {}, 0};
    Commands both{[&] { for (int i = 0; i < 2; i++) { game_hourly(&game_world, &nothing); note_hour(); } }, 1};
    play_batch(&both);
}
static void name_quietly() {
    static unsigned long long serial;
    char name[256];
    game_rename(&game_world.countries[QUIET_ROW], name, (uint64_t)snprintf(name, sizeof name, "8/%llu %0220d", ++serial, 0));
}
static void changes_and_names() { change_quietly(); strike(0, truth.struck[0] + 1); name_quietly(); }
// The game goes on without the reader at every step that a reading has, each several times in one run. Nobody stands still for it, so the test costs no time and hits just that step.
static void cut_steps() {
    struct Step { Place place; int64_t pass; const char *where; };
    constexpr int ROUNDS = 3, WHOLE = 2, NAMES = 250;
    const Step steps[] = {{AT_GATE, 1, "behind the shut gate"}, {AT_READ, 1, "before the first byte"}, {AT_LOCKED_READ, 1, "at the first tables"}, {AT_PASS, 1, "in the comparison"}, {AT_PART, 1, "in the first job"}, {AT_PART, 6, "in the last job"}, {AT_ERRAND, 2, "in a job of a job"},
        {AT_OVER, 1, "when all is read and the gate is still shut"}, {AT_TELL, 1, "in the telling"}, {AT_JOB, 3, "in a job of the telling"}, {AT_FRAME, 1, "at the frame"}, {AT_KEPT, 1, "behind the frame"}, {AT_TOLD, 1, "behind the telling"}, {AT_LOWERED, 1, "when it has just given way"}};
    Recorder r(dll, folder);
    check(begins(r), "ready");
    int32_t from = game_world.hour;
    bool goes_on = true;
    size_t cuts = 0, missed = 0;
    auto hour = [&] { quiet_hour([] { changes_and_names(); for (int i = 1; i < NAMES; i++) name_quietly(); }); goes_on = goes_on && wait_until([&] { return r.has_stopped() || !r.look().unread; }, 10000) && !r.has_stopped(); };
    for (int round = 0; round < ROUNDS && goes_on; round++) for (const Step &step : steps) {
        r.rehearse(step.place, CUT, step.pass);
        hour();
        bool reached = wait_until([&] { return r.reached(step.place) != 0; }, 5000);
        if (!reached) { missed++; printf("INFO never came %s\n", step.where); r.rehearse(step.place, NOTHING, 0); }
        cuts++;
        Sleep(20); // until he is back no hook is heard, and nothing else says so
        for (int i = 0; i < WHOLE && goes_on; i++) hour();
        if (!goes_on) { Sleep(1000); printf("INFO it ended behind a cut %s, round %d: %s\n", step.where, round, r.file(L"bin\\collector.error.txt").c_str()); break; }
    }
    check(goes_on && !missed, "%zu cuts, at each step of a reading, and the recording goes on", cuts);
    if (!goes_on) return;
    int32_t to = game_world.hour;
    r.settle_status(); r.settle_status();
    std::string status = r.status();
    check(has(status, "\"worker_panic\":null") && has(status, "\"readings_broken\":0") && !has(status, "\"readings_cut_short\":0"), "nothing trapped");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.pictures == 0, "no text is another than its event names: %zu", v.pictures);
    size_t there = 0;
    for (int32_t hour = from + 1; hour <= to; hour++) there += frame_of(s, hour) != nullptr;
    check(v.lost == s.lost && s.lost <= cuts && there + s.lost == (size_t)(to - from), "each of %d hours is there or lost by name: %zu and %llu, %zu late", to - from, there, s.lost, v.late);
    check(v.names == (size_t)(to - from) * NAMES, "each name is told once: %zu", v.names);
    check_session(s, v, 0);
    check_game();
}
static void cut_short() {
    enum { WITHOUT = 5 };
    struct Stuck { uint32_t place; bool is_killed, is_held; const char *where; };
    constexpr double LEAST = 700, MOST = 2000, ALL_THE_REST = 500;
    Recorder r(dll, folder);
    check(begins(r), "ready");
    std::vector<int32_t> told;
    int32_t from = game_world.hour;
    for (Stuck at : {Stuck{AT_READ, false, false, "before the first byte"}, Stuck{AT_LOCKED_READ, true, false, "in the middle, and the recorder is killed"}, Stuck{AT_READ, false, true, "for an update that waits for it"}, Stuck{AT_TELL, true, false, "in the telling, and the recorder is killed"}}) {
        r.rehearse(at.place, WAIT, 1);
        double first = 0, rest = 0;
        if (at.is_held) {
            first = ms_of(two_updates_in_a_batch);
        } else {
            quiet_hour(changes_and_names);
            check(wait_until([&] { return r.reached(at.place) != 0; }), "the reader stands still %s", at.where);
            if (at.place == AT_TELL) { told.push_back(game_world.hour); quiet_hour(change_quietly); }
            if (at.is_killed) r.close();
            first = ms_of([] { quiet_hour(change_quietly); });
        }
        check(first > LEAST && first < MOST, "the game waits for it for a while and goes on: %.0f ms, %s", first, at.where);
        for (int i = 0; i < WITHOUT; i++) rest += ms_of([] { quiet_hour(change_quietly); });
        check(rest < ALL_THE_REST, "and doesn't wait again while it stands there: %d hours in %.0f ms", WITHOUT, rest);
        r.rehearse(at.place, NOTHING, 0);
        if (at.is_killed) check(r.come_back(), "the next recorder finds what the first has left");
        bool goes_on = true;
        auto rests = [&] { goes_on = goes_on && wait_until([&] { return r.has_stopped() || !r.look().unread; }, 10000) && !r.has_stopped(); };
        Sleep(50);
        for (int i = 0; i < 4 && goes_on; i++) { quiet_hour(changes_and_names); rests(); }
        if (!goes_on) Sleep(1000);
        check(goes_on, "the reader comes back, and the recording goes on: %s", goes_on ? "without a word" : r.file(L"bin\\collector.error.txt").c_str());
        if (!goes_on) return;
    }
    int32_t to = game_world.hour;
    r.settle_status(); r.settle_status();
    std::string status = r.status(), progress = r.file(L"progress");
    check(has(status, "\"readings_cut_short\":3,") || has(status, "\"readings_cut_short\":3}"), "the status counts the three readings");
    check(has(progress, "reading_cut_short: the game went on without it") && has(progress, "reading_stood hard_faults=") && has(progress, "reading_stood thread="), "and the steps name them, and say how our threads stood");
    check(!r.has_stopped() && r.leave(), "it records to the end, is called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn + v.newer + v.stale + v.broken_hours == 0, "no hour has a value of another: %zu torn, %zu newer, %zu old, %zu out of order", v.torn, v.newer, v.stale, v.broken_hours);
    size_t worlds = 0;
    for (size_t i = 1; i < s.frames.size(); i++) worlds += s.frames[i].world != s.frames[i - 1].world;
    check(worlds == 0 && v.loaded == 0, "nobody has loaded a save, and no frame says so: %zu other worlds, %zu worlds without an hour", worlds, v.loaded);
    check(s.lost >= 3 * (WITHOUT - 1) && s.hours == v.frames + s.lost && v.lost == s.lost, "each hour without a reading is counted as lost and named: %llu of %llu, %zu recorded, %llu named", s.lost, s.hours, v.frames, v.lost);
    size_t whole = 0;
    for (int32_t hour = from + 1; hour <= to; hour++) whole += frame_of(s, hour) != nullptr;
    check(whole >= 4 * 3 && v.holes + v.numbers == 0 && v.events >= 4 * 3, "the hours behind it are whole, and their events are there: %zu hours, %zu events, %zu missing", whole, v.events, v.holes + v.numbers);
    for (int32_t hour : told) check(frame_of(s, hour) != nullptr, "the hour that was only told late is recorded");
    check_game();
}

// A reader that is slow and gets on is waited for once, for as long as it takes, and costs no hour.
static void slow_reader() {
    struct Slow { Place place; What what; int ms; const char *how; };
    constexpr double MORE = 700;
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    check(begins(r), "ready");
    uint64_t save = 3;
    for (Slow at : {Slow{AT_READ, SLOW, 1300, "in small steps"}, Slow{AT_READ, SLOW, 2000, "in small steps"}, Slow{AT_READ, SLOW, 3500, "in small steps"}, Slow{AT_READ, COMPUTES, 2000, "with work alone"}, Slow{AT_TELL, SLOW, 1300, "in small steps, but telling"}}) {
        r.rehearse(at.place, at.what, at.ms);
        truth.hours.clear();
        game_world_load(&game_world, save++);
        double longest = 0, all = 0;
        for (int i = 0; i < 8; i++) { double took = ms_of([] { quiet_hour(change_quietly); }); all += took; if (took > longest) longest = took; }
        r.settle();
        check(longest < at.ms + MORE && all < at.ms + 2 * MORE, "a new world takes %d ms, %s: the game stands for %.0f ms at the longest and %.0f in all", at.ms, at.how, longest, all);
    }
    r.settle_status(); r.settle_status();
    std::string status = r.status();
    check(has(status, "\"readings_cut_short\":0,") || has(status, "\"readings_cut_short\":0}"), "no reading was cut short");
    check(!r.has_stopped() && r.leave(), "it records to the end, is called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t hours = 0;
    for (auto &f : s.frames) hours += !f.loaded;
    check(s.lost == 0 && s.lost_to_load == 0 && s.worlds_unread == 0 && hours == s.hours && hours == 3 + 5 * 8, "every hour is recorded: %zu of %llu, %llu lost", hours, s.hours, s.lost);
    check_game();
}

const std::vector<Scenario> telling_scenarios = {{L"slow-reader", slow_reader}, {L"tell-writes", writes}, {L"cut-short", cut_short}, {L"cut-steps", cut_steps}, {L"tell-load", load_meanwhile}, {L"load-often", load_often}, {L"tell-next", next_hour}, {L"tell-held", without_a_reader}, {L"held-no-room", no_room_to_read}, {L"held-load", world_without_a_reader}, {L"tell-stop", stop_meanwhile}, {L"images", images}};
