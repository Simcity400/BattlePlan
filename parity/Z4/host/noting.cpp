#include "scenarios.h"
#include <memory>

struct Told { uint64_t by_short, by_long, faults, chunks, near_slot; };
static uint64_t number_in(const std::string &status, const char *field) {
    size_t at = status.find("\"notes\":{");
    at = at == std::string::npos ? at : status.find(std::string("\"") + field + "\":", at);
    return at == std::string::npos ? ~0ull : strtoull(status.c_str() + at + strlen(field) + 3, nullptr, 10);
}
static Told told(const Recorder &r) {
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    return {number_in(status, "short"), number_in(status, "long"), number_in(status, "faults"), number_in(status, "chunks"), number_in(status, "near_slot")};
}
static uint64_t calls_of(const std::string &status, const char *family, const char *field = "calls") {
    size_t at = status.find(std::string("\"") + family + "\":{\"kind\"");
    at = at == std::string::npos ? at : status.find(std::string("\"") + field + "\":", at);
    return at == std::string::npos ? ~0ull : strtoull(status.c_str() + at + strlen(field) + 3, nullptr, 10);
}
static void in_a_batch(const std::function<void()> &work) {
    Commands batch{work, 1};
    play_batch(&batch);
}
static bool leaves(Recorder &r) {
    bool gone = r.leave();
    check(gone, "called off, done and gone");
    check_left(r, nullptr);
    return gone;
}

static void notes(Place rehearsed) {
    Recorder r(dll, folder);
    hold_the_attach(r, [&] { if (rehearsed != AT_BEFORE) r.rehearse(rehearsed, ALWAYS, 0); });
    check(r.wait_ready() && r.reads(), "ready");
    {
        Crowd crowd;
        for (int i = 0; i < 300; i++) play_hour();
    }
    r.settle();
    r.settle_status();
    Told t = told(r);
    uint64_t orders = calls_of(r.status(), "orders"), only_noted = calls_of(r.status(), "orders", "noted_calls");
    printf("NOTE %llu notes on the short way, %llu by the C frame, %llu words that couldn't be read, %llu pieces of memory for them\n", t.by_short, t.by_long, t.faults, t.chunks);
    if (rehearsed == AT_LONG_WAY) check(!t.by_short && t.by_long > 1000, "each note was written by the C frame: %llu", t.by_long);
    else if (rehearsed == AT_COARSE_CLOCK) check(t.by_short > 1500 && t.by_long > 1000, "without an even clock what is told is noted by the C frame alone: %llu on the short way, %llu by the frame", t.by_short, t.by_long);
    else check(t.by_short > 1500 && t.by_long > 1000 && t.faults > 20, "in a batch notes are written on the short way (%llu), elsewhere by the C frame (%llu), and a word that isn't there costs nobody anything (%llu)", t.by_short, t.by_long, t.faults);
    check(only_noted >= t.by_short && only_noted <= t.by_short + 100, "the family says how many of its calls only wrote a note: %llu", only_noted);
    check((t.near_slot != 0) == (rehearsed != AT_NO_SLOT), "the cursor lies %s", rehearsed == AT_NO_SLOT ? "among the DLL's own thread variables" : "in the thread's own block");
    check(orders >= t.by_short + t.by_long && orders <= t.by_short + t.by_long + 100, "each call of a noted hook is counted: %llu", orders);
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t decrees = 0;
    for (auto &f : s.frames) for (auto &e : f.events) decrees += e.hook == DECREE;
    check(decrees > 300, "%zu decrees were told behind the hour, by pointers behind pointers", decrees);
    check_session(s, judge(s), 0);
    check_game();
}

static void trapped() {
    family_goes("orders", "decree: ", [](const Recorder &) { in_a_batch([] { enlist(5, 7); game_decree(3, 1, 0x7777, nullptr); enlist(QUIET_ROW, 70); strike(0, truth.struck[0] + 1); }); }, {DECREE, PROCLAIM});
}

static void halfway() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    uint64_t before = told(r).by_short;
    Commands nothing{[] {}, 0};
    std::function<void()> update = [&] { game_hourly(&game_world, &nothing); note_hour(); };
    in_a_batch([&] {
        enlist(3, 1);
        update();
        stock_does = &update;
        enlist(QUIET_ROW, 5000);
    });
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    check(told(r).by_short > before, "the function came on the short way");
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t half_done = 0;
    for (auto &f : s.frames) half_done += f.halfway;
    check(v.torn == 0, "its half-done change stands in no hour that doesn't say so: %zu frames, %llu hours lost", v.frames, s.lost);
    check(s.lost == 0 && half_done == 1, "no hour is lost, and that one alone says that it was read in the middle of a change: %llu lost, %zu", s.lost, half_done);
    check_session(s, v, 0);
    check_game();
}

static void worlds() {
    constexpr uint64_t SAVE = 6;
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
    uint64_t number = truth.decreed[0];
    in_a_batch([] {
        for (int i = 0; i < 3; i++) decree(0);
        game_world_load(&game_world, SAVE);
        for (int i = 0; i < 2; i++) decree(0);
    });
    r.settle();
    for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    std::vector<uint64_t> in;
    uint64_t next = number + 1, wrong = 0;
    for (auto &f : s.frames) for (auto &e : f.events) if (e.hook == DECREE) { in.push_back(e.world); wrong += e.fields[1] != next++; }
    check(in.size() == 5 && !wrong && in[0] == in[2] && in[3] == in[4] && in[3] > in[2], "each event says in which world its call was, though all were told behind both: %zu", in.size());
    check(in.size() == 5 && in[3] == s.frames.back().world && in[0] < in[3], "the last two happened in the world that was loaded");
    size_t right = 0;
    for (auto &f : s.frames) if (f.loaded && f.world == s.frames.back().world) for (auto &row : f.changed) right += row.stock == saved_stock(SAVE, row.row);
    check(right == ROWS, "and that world is read whole: %zu of %u rows", right, ROWS);
    check_game();
}

static void many() {
    constexpr int NOTES = 40000, BATCHES = 30;
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    int64_t before = game_world.countries[7].stock;
    for (int i = 0; i < BATCHES; i++) { in_a_batch([] { for (int k = 0; k < NOTES; k++) enlist(7, 1); }); if (i % 5 == 4) Sleep(20); }
    Told t = told(r);
    check(t.chunks * 32768 < 40 * 1024 * 1024 && t.by_short + t.by_long >= (uint64_t)NOTES * BATCHES, "in a paused game notes are played without any hour: %llu notes, %llu MiB of memory", t.by_short + t.by_long, t.chunks / 32);
    quiet_hour();
    r.settle();
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    int64_t stock = 0;
    for (auto &f : s.frames) for (auto &row : f.changed) if (row.row == 7) stock = row.stock;
    check(stock == before + NOTES * BATCHES, "and no touch is lost: %lld", stock);
    check_session(s, judge(s), 0);
    check_game();
}

static void next_batch() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    int64_t before = game_world.countries[QUIET_ROW].stock;
    int32_t hour = 0;
    std::atomic<bool> is_in{false};
    r.rehearse(AT_GATE, WAIT, 1);
    std::thread player([&] {
        quiet_hour();
        hour = game_world.hour;
        in_a_batch([&] { is_in = true; enlist(QUIET_ROW, 3000); });
    });
    check(wait_until([&] { return r.reached(AT_GATE) != 0 && r.look().waiting != 0; }) && !is_in, "the next batch waits until the hour before it is read");
    r.rehearse(AT_GATE, NOTHING, 0);
    player.join();
    r.settle();
    quiet_hour();
    r.settle();
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    int64_t then = INT64_MIN, stock = INT64_MIN;
    for (auto &f : s.frames) { for (auto &row : f.changed) if (row.row == QUIET_ROW) stock = row.stock; if (f.hour == hour) then = stock; }
    check(then == before && stock == before + 3000, "the hour has nothing of what that batch did, and the next one has it");
    check_session(s, judge(s), 0);
    check_game();
}

static void after_batch() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    for (int i = 0; i < 300; i++) {
        quiet_hour();
        set_stock(QUIET_ROW, 1, 0);
        r.settle();
    }
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.newer == 0 && v.late == 0 && s.lost == 0, "a writer right behind the batch that ended an hour waits for it: of %zu hours %zu say that they are late, and %zu hold his value without a word", v.frames, v.late, v.newer);
    check_session(s, v, 0);
    check_game();
}
static uint64_t late_hours(const Recorder &r) {
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    const char *at = strstr(status.c_str(), "\"hours_late\":");
    return at ? strtoull(at + 13, nullptr, 10) : ~0ull;
}
int32_t hold_an_hour_up(Recorder &r) {
    std::atomic<bool> there{false}, go{false};
    std::function<void()> sleeps = [&] { there = true; while (!go) Sleep(1); };
    std::thread writer([&] { stock_does = &sleeps; set_stock(3, 1, 0); });
    while (!there) Sleep(0);
    quiet_hour();
    int32_t hour = game_world.hour;
    in_a_batch([] { set_stock(QUIET_ROW, 1, 0); });
    go = true;
    writer.join();
    r.settle();
    return hour;
}
static void held_up() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::vector<int32_t> held;
    for (int i = 0; i < 5; i++) {
        held.push_back(hold_an_hour_up(r));
        quiet_hour();
        r.settle();
    }
    uint64_t counted = late_hours(r);
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    std::vector<int32_t> named;
    for (auto &f : s.frames) if (f.late) named.push_back(f.hour);
    check(named == held && counted == held.size() && s.lost == 0, "an hour that a sleeping writer on another thread held up is recorded and says so, and no other one does: %zu of %zu, the status counts %llu", named.size(), held.size(), counted);
    check_session(s, judge(s), 0);
    check_game();
}

static void passed_by() {
    constexpr uint32_t WRITER = 5;
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::atomic<bool> there{false}, go{false};
    std::function<void()> sleeps = [&] { there = true; while (!go) Sleep(1); };
    std::thread writer([&] {
        for (int i = 0; i < 2; i++) { strike(WRITER, truth.struck[WRITER] + 1); decree(WRITER); }
        stock_does = &sleeps;
        set_stock(3, 1, 0);
    });
    while (!there) Sleep(0);
    quiet_hour();
    quiet_hour();
    go = true;
    writer.join();
    r.settle();
    for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    size_t half_done = 0;
    std::string order;
    for (auto &f : s.frames) {
        half_done += f.halfway;
        for (auto &e : f.events) if ((e.hook == STRIKE || e.hook == DECREE) && (uint32_t)e.fields[0] == WRITER) order += (e.hook == STRIKE ? "s" : "d") + std::to_string(e.fields[1]);
    }
    check(half_done == 1 && s.lost == 0, "the hour was read past a writer that sleeps, and says so: %zu, %llu lost", half_done, s.lost);
    check(order == "s1d1s2d2", "what he told himself stands in its place among his notes: %s", order.c_str());
    check_session(s, judge(s), 0);
    check_game();
}

static void helps() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    uint64_t before = r.look().helped;
    r.rehearse(AT_PASS, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_PASS) != 0; }), "the reader loses its processor at the beginning of the pass");
    std::atomic<bool> through{false};
    std::thread waiter([&] { set_stock(3, 1, 0); through = true; });
    bool helped = wait_until([&] { return r.look().helped > before; }, 10000);
    check(helped && r.look().gate && !through, "who comes to the gate does the pass meanwhile: %llu jobs", r.look().helped - before);
    r.rehearse(AT_PASS, NOTHING, 0);
    waiter.join();
    r.settle();

    r.rehearse(AT_PASS, WAIT, 1);
    r.rehearse(AT_HELP, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_PASS) != 0; }), "once more");
    through = false;
    std::thread stuck([&] { set_stock(4, 1, 0); through = true; });
    check(wait_until([&] { return r.reached(AT_HELP) != 0; }), "this time the one who helps loses his processor in the middle of a job");
    r.rehearse(AT_PASS, NOTHING, 0);
    bool open = wait_until([&] { return !r.look().gate; }, 10000);
    std::atomic<bool> other{false};
    std::thread third([&] { set_stock(5, 1, 0); other = true; });
    check(open && wait_until([&] { return other.load(); }, 10000) && !through, "the reader does that job again, the hour is read, and nobody else waits for him");
    third.join();
    r.settle();
    uint64_t lost = late_hours(r);
    for (int i = 0; i < 4; i++) { play_hour(); r.settle(); }
    check(!through && !r.look().gate && late_hours(r) == lost, "four more hours are compared, read and told while he is still in that job");
    check(wait_until([&] { return strstr(r.status().c_str(), "\"aside\":1,") != nullptr; }, 10000), "what he looks at stays, he alone is still in a pass, and the hours go on with another");
    r.rehearse(AT_HELP, NOTHING, 0);
    stuck.join();
    r.settle();
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    check(wait_until([&] { return strstr(r.status().c_str(), "\"aside\":0,") != nullptr; }, 10000), "once he is through nobody is in a pass any more");
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

static uint64_t refused(const Recorder &r) {
    r.settle_status();
    r.settle_status();
    std::string status = r.status();
    const char *at = strstr(status.c_str(), "\"captures_refused\":");
    return at ? strtoull(at + 19, nullptr, 10) : ~0ull;
}
static void busy_writer() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    bool waited = false;
    for (int turn = 0; turn < 20 && !waited; turn++) {
        uint64_t before = refused(r);
        std::atomic<bool> go{false}, there{false}, through{false};
        std::function<void()> works = [&] { there = true; while (!go) YieldProcessor(); };
        std::thread writer([&] { stock_does = &works; set_stock(QUIET_ROW, 1, 0); });
        while (!there) SwitchToThread();
        quiet_hour();
        std::thread other([&] { set_stock(3, 1, 0); through = true; });
        wait_until([&] { return r.look().waiting != 0 || through; });
        for (ULONGLONG t = microseconds(); microseconds() - t < 8000;) SwitchToThread();
        bool still = !through;
        go = true;
        writer.join();
        other.join();
        bool is_read = refused(r) == before;
        if (!is_read) quiet_hour();
        r.settle();
        waited = still && is_read;
    }
    check(waited, "a writer that is at work and doesn't sleep gets the time it needs, though somebody waits at the gate");
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    check(s.lost == 0, "no hour is lost: %llu", s.lost);
    check_session(s, judge(s), 0);
    check_game();
}

static void own_store() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    uint64_t before = calls_of(r.status(), "stocks");
    r.rehearse(AT_GATE, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_GATE) != 0; }), "the reader stands behind the shut gate");
    std::atomic<Country *> lent{nullptr};
    std::atomic<bool> own{false}, others{false}, shared{false}, goes{false};
    std::thread first([&] { lent = &own_country; for (int i = 1; i <= 1000; i++) if (game_set_stock(&own_country, 1, 0) != i) truth.wrong++; own = true; while (!goes) Sleep(1); });
    check(wait_until([&] { return own.load(); }, 10000) && r.look().gate, "a thread that writes to what is its own passes the shut gate");
    std::thread second([&] { game_set_stock(lent, 1, 0); others = true; }), third([&] { set_stock(QUIET_ROW, 1, 0); shared = true; });
    check(wait_until([&] { return r.look().waiting >= 2; }) && !others && !shared, "one that writes to another thread's own, or to what all share, waits there");
    r.rehearse(AT_GATE, NOTHING, 0);
    second.join();
    third.join();
    goes = true;
    first.join();
    r.settle();
    quiet_hour();
    r.settle();
    r.settle_status();
    r.settle_status();
    uint64_t calls = calls_of(r.status(), "stocks") - before;
    check(calls < 100, "and the passed calls are nobody's: %llu are counted", calls);
    leaves(r);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn == 0 && s.lost == 0, "no hour has anything of it: %zu torn, %llu lost", v.torn, s.lost);
    check_session(s, v, 0);
    check_game();
}

const std::vector<Scenario> noting_scenarios = {{L"own-store", own_store}, {L"busy-writer", busy_writer}, {L"notes", [] { notes(AT_BEFORE); }}, {L"notes-far", [] { notes(AT_NO_SLOT); }}, {L"notes-coarse", [] { notes(AT_COARSE_CLOCK); }}, {L"notes-long", [] { notes(AT_LONG_WAY); }}, {L"notes-trap", trapped}, {L"notes-halfway", halfway},
    {L"notes-passed", passed_by}, {L"notes-worlds", worlds}, {L"notes-many", many}, {L"next-batch", next_batch}, {L"after-batch", after_batch}, {L"held-up", held_up}, {L"helps", helps}};
