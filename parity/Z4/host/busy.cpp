#include "scenarios.h"
#include <algorithm>
#include <random>

static uint64_t number_after(const std::string &status, const char *name) {
    size_t at = status.find(name);
    return at == std::string::npos ? ~0ull : strtoull(status.c_str() + at + strlen(name), nullptr, 10);
}
static void in_a_batch(const std::function<void()> &work) { Commands batch{work, 1}; play_batch(&batch); }
static double part_of(std::vector<double> all, double part) { std::sort(all.begin(), all.end()); return all.empty() ? 0 : all[(size_t)(part * (double)(all.size() - 1))]; }
static double exactly() { return (double)microseconds(); }
static void wait_for(double us) { for (double t = exactly(); exactly() - t < us;) YieldProcessor(); }
struct Stood {
    double last = exactly(), longest = 0, all = 0;
    int times = 0;
    void look() {
        double now = exactly(), gap = now - last;
        if (gap > 5000) { times++; all += gap; longest = (std::max)(longest, gap); }
        last = now;
    }
};

struct Busy { double length, pause; unsigned writers, batchers, burners, processors; uint64_t lines; uint32_t calls; int hours; };
static Busy asked_for() {
    Busy b{};
    const char *words = getenv("Z4_BUSY");
    if (!words || sscanf(words, "%lf %lf %u %u %u %u %llu %u %d", &b.length, &b.pause, &b.writers, &b.batchers, &b.burners, &b.processors, &b.lines, &b.calls, &b.hours) != 9) check(false, "Z4_BUSY says what to play");
    return b;
}
static void hours_beside(const Busy &b) {
    if (b.processors) SetProcessAffinityMask(GetCurrentProcess(), ((1ull << b.processors) - 1) << (std::thread::hardware_concurrency() > b.processors ? std::thread::hardware_concurrency() - b.processors : 0));
    bool alone = getenv("Z4_ALONE") != nullptr;
    Recorder r(dll, folder);
    check(alone || (r.attach() && r.reads()), "ready");
    static std::vector<uint8_t> bulk(320000 * 64 + 64, 1);
    game_world.bulk = (uint8_t *)(((uintptr_t)bulk.data() + 63) & ~63ull);
    game_world.bulk_lines = b.lines;
    std::atomic<bool> stop{false};
    std::vector<std::thread> others;
    for (unsigned i = 0; i < b.burners; i++) others.emplace_back([&] { while (!stop) YieldProcessor(); });
    for (unsigned i = 0; i < b.batchers; i++) others.emplace_back([&, i] {
        std::minstd_rand dice(i + 50);
        while (!stop) {
            in_a_batch([&] { for (int k = 0; k < 20; k++) { enlist(dice() % QUIET_ROW, 1); set_stock(dice() % QUIET_ROW, 1, 5); } decree(10 + i); strike(10 + i, truth.struck[10 + i] + 1); });
            Sleep(1);
        }
    });
    std::vector<double> waits, updates;
    Stood stood;
    double each = 0;
    {
        Crowd crowd(b.writers);
        Commands nothing{[] {}, 0};
        double began = exactly();
        stood = Stood{};
        for (int i = 0; i < b.hours; i++) {
            in_a_batch([&] {
                stood.look();
                set_stock(QUIET_ROW, 1, 0);
                for (uint32_t k = 0; k < b.calls; k++) enlist(k % QUIET_ROW, 1);
                stood.look();
                for (double t = exactly(); exactly() - t < b.length * 1000;) { YieldProcessor(); stood.look(); }
                for (uint64_t k = (uint64_t)i % 100; k < b.lines; k += 100) game_world.bulk[k * 64 + 16]++;
                double from = exactly();
                game_hourly(&game_world, &nothing);
                updates.push_back(exactly() - from);
                strike(0, truth.struck[0] + 1);
                note_hour();
                stood.look();
            });
            stood.look();
            wait_for(b.pause * 1000);
            stood.look();
            double from = exactly();
            in_a_batch([] {});
            waits.push_back(exactly() - from);
            stood.look();
        }
        each = (exactly() - began) / 1000 / b.hours;
        stop = true;
        for (auto &t : others) t.join();
    }
    printf("NOTE the game's thread stood still for more than 5 ms %d times, %.0f ms at the longest and %.2f ms an hour; an hour took %.2f ms\n", stood.times, stood.longest / 1e3, stood.all / 1e3 / b.hours, each);
    if (alone) {
        printf("NOTE without the recorder, %u threads that never sleep, %u processors: the next batch took %.1f us in the middle, %.0f at 99 of 100, %.0f at the longest, an update %.1f, %.0f and %.0f\n", b.burners, b.processors ? b.processors : std::thread::hardware_concurrency(), part_of(waits, .5), part_of(waits, .99), part_of(waits, 1), part_of(updates, .5), part_of(updates, .99), part_of(updates, 1));
        return;
    }
    r.settle(); r.settle_status(); r.settle_status();
    std::string status = r.status();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    printf("NOTE %.0f ms an hour, %u writers and %u batches beside it, %u threads that never sleep, %u processors: of %llu hours %zu are late and %llu lost; captures refused %llu; the next batch waited %.1f us in the middle, %.0f at 99 of 100, %.0f at the longest, an update %.1f, %.0f and %.0f; any thread %.0f at the longest\n",
        b.length, b.writers, b.batchers, b.burners, b.processors ? b.processors : std::thread::hardware_concurrency(), s.hours, v.late, s.lost, number_after(status, "\"captures_refused\":"),
        part_of(waits, .5), part_of(waits, .99), part_of(waits, 1), part_of(updates, .5), part_of(updates, .99), part_of(updates, 1), (double)number_after(status, "\"writer_wait_max_ns\":") / 1e3);
    check(s.lost == 0 && s.hours >= (uint64_t)b.hours, "on a computer this full no hour is lost: %llu of %llu", s.lost, s.hours);
    check(v.late * 100 <= v.frames, "and hardly one is read late: %zu of %zu", v.late, v.frames);
    printf("NOTE our threads gave way in %llu hours, and in %llu not, because others leave no processor idle\n", number_after(status, "\"gave_way\":"), number_after(status, "\"hours_starved\":"));
    check_session(s, v, 0);
    check_game();
}

static int64_t stock_then(const Session &s, int32_t hour, uint32_t row) {
    int64_t stock = INT64_MIN;
    for (auto &f : s.frames) { for (auto &r : f.changed) if (r.row == row) stock = r.stock; if (f.hour == hour) break; }
    return stock;
}

static void starved() {
    constexpr int TURNS_HERE = 6;
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    DWORD_PTR last = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &last, &all);
    while (last & (last - 1)) last &= last - 1;
    double longest = 0;
    int kept_out = 0;
    for (int turn = 0; turn < TURNS_HERE; turn++) {
        std::atomic<bool> there{false}, burns{false}, stop{false}, out{false};
        std::function<void()> works = [&] { there = true; while (!burns) YieldProcessor(); for (int i = 0; i < 2000; i++) YieldProcessor(); };
        std::thread writer([&] {
            SetThreadAffinityMask(GetCurrentThread(), last);
            stock_does = &works;
            if (turn % 2) in_a_batch([] { enlist(QUIET_ROW, 1); }); else set_stock(QUIET_ROW, 1, 0);
            out = true;
            while (!stop) Sleep(0);
        });
        while (!there) Sleep(0);
        SetThreadPriority(writer.native_handle(), THREAD_PRIORITY_LOWEST);
        std::thread burner([&] { SetThreadAffinityMask(GetCurrentThread(), last); burns = true; while (!stop) YieldProcessor(); });
        while (!burns) Sleep(0);
        kept_out += !out;
        double from = exactly();
        quiet_hour();
        quiet_hour();
        longest = (std::max)(longest, exactly() - from);
        check(GetThreadPriority(writer.native_handle()) == THREAD_PRIORITY_LOWEST, "whoever was helped has its own priority again");
        stop = true;
        burner.join();
        writer.join();
        r.settle();
        quiet_hour();
        r.settle();
    }
    check(kept_out == TURNS_HERE, "a writer lost its processor in the middle of a hook, and somebody else keeps it");
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(s.lost == 0 && v.late == 0, "it is helped out, and both hours are read in time: %zu late, %llu lost, and the two took %.1f ms at the longest", v.late, s.lost, longest / 1e3);
    check_session(s, v, 0);
    check_game();
}

static void under_way(bool changes) {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::vector<std::pair<int32_t, int64_t>> expected;
    for (int turn = 0; turn < 8; turn++) {
        std::atomic<bool> there{false}, go{false};
        std::thread other([&] {
            in_a_batch([&] {
                enlist(QUIET_ROW, 1);
                enlist(QUIET_ROW, 1);
                there = true;
                while (!go) YieldProcessor();
                if (!changes) return;
                if (turn % 2) set_stock(QUIET_ROW, 3000, 0);
                for (int i = 0; i < 50; i++) enlist(QUIET_ROW, 100);
                set_stock(QUIET_ROW, 3000, 0);
            });
        });
        while (!there) Sleep(0);
        quiet_hour();
        expected.emplace_back(game_world.hour, game_world.countries[QUIET_ROW].stock);
        go = true;
        in_a_batch([] {});
        other.join();
        r.settle();
        quiet_hour();
        r.settle();
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t exact = 0;
    for (auto &[hour, stock] : expected) exact += stock_then(s, hour, QUIET_ROW) == stock;
    check(s.lost == 0 && v.late == 0, "another thread's batch that was only under way as an hour ended makes nobody late: %zu late, %llu lost", v.late, s.lost);
    check(exact == expected.size(), "and nothing that it did behind the end is in the hour: %zu of %zu are exact", exact, expected.size());
    check_session(s, v, 0);
    check_game();
}

extern "C" void game_enter_passage(void *);

static void nested() {
    enum { LIVE, ONE_NOTE, NOTES, LOOK, NOTHING_MORE, KINDS };
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::vector<int32_t> expected, named;
    std::vector<std::pair<int32_t, int64_t>> ends;
    for (int turn = 0; turn < 3 * KINDS; turn++) {
        int kind = turn % KINDS, outer = turn / KINDS;
        std::atomic<bool> there{false}, go{false};
        std::function<void()> goes_on = [&] {
            there = true;
            while (!go) YieldProcessor();
            if (kind == LIVE) set_stock(QUIET_ROW, 5000, 0);
            if (kind == ONE_NOTE) enlist(QUIET_ROW, 5000);
            if (kind == NOTES) for (int i = 0; i < 50; i++) enlist(QUIET_ROW, 100);
            if (kind == LOOK) forecast(QUIET_ROW);
        };
        std::thread other([&] {
            in_a_batch([&] {
                if (outer) { enlist(3, 1); enlist(3, 1); }
                stock_does = &goes_on;
                if (outer == 1) enlist(3, 1); else set_stock(3, 1, 0);
            });
        });
        while (!there) Sleep(0);
        quiet_hour();
        if (kind == NOTHING_MORE) ends.emplace_back(game_world.hour, game_world.countries[QUIET_ROW].stock); else expected.push_back(game_world.hour);
        go = true;
        in_a_batch([] {});
        other.join();
        r.settle();
        quiet_hour();
        r.settle();
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t exact = 0;
    for (auto &f : s.frames) if (f.late) named.push_back(f.hour);
    for (auto &[hour, stock] : ends) exact += stock_then(s, hour, QUIET_ROW) == stock;
    check(named == expected && s.lost == 0, "each hour behind whose end another thread went on in the middle of a function says so, and no other one does: %zu named, %zu expected, %llu lost", named.size(), expected.size(), s.lost);
    check(exact == ends.size(), "a function that only came to its end holds nobody up: %zu of %zu are exact", exact, ends.size());
    check_session(s, v, 0);
    check_game();
}

static void looked_at() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::vector<int32_t> expected, named;
    for (bool begins_before : {false, true}) {
        std::atomic<bool> there{false}, go{false};
        std::function<void()> goes_on = [&] { there = true; while (!go) YieldProcessor(); };
        std::thread other([&] { in_a_batch([&] {
            uint64_t seen[64]{};
            if (begins_before) { forecast_does = &goes_on; forecast(QUIET_ROW); } else { goes_on(); game_enter_passage(seen); }
        }); });
        while (!there) Sleep(0);
        quiet_hour();
        expected.push_back(game_world.hour);
        go = true;
        in_a_batch([] {});
        other.join();
        r.settle();
        quiet_hour();
        r.settle();
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    for (auto &f : s.frames) if (f.late) named.push_back(f.hour);
    check(named == expected && s.lost == 0, "what another thread's batch tells behind an hour's end stands in no hour that doesn't say so, also when the look began before it: %zu named, %zu expected", named.size(), expected.size());
    check_game();
}

static void looked_outside() {
    enum { BEFORE = 3, BEHIND = 5, PASSED = 2, TURNS_HERE = 8 };
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::vector<int32_t> cut, expected, named;
    int waited = 0;
    for (int turn = 0; turn < TURNS_HERE; turn++) {
        bool in_a_change = turn % 2;
        std::atomic<bool> there{false}, go{false};
        std::function<void()> goes_on = [&] { there = true; while (!go) YieldProcessor(); if (in_a_change) forecast(QUIET_ROW); };
        std::thread slow([&] { stock_does = &goes_on; set_stock(QUIET_ROW, 1, 0); });
        while (!there) Sleep(0);
        if (!in_a_change) std::thread([] { for (int i = 0; i < BEFORE; i++) forecast(QUIET_ROW); }).join();
        quiet_hour();
        (in_a_change ? expected : cut).push_back(game_world.hour);
        if (!in_a_change) std::thread([] {
            uint64_t seen[64]{};
            for (int i = 0; i < BEHIND; i++) forecast(QUIET_ROW);
            for (int i = 0; i < PASSED; i++) game_enter_passage(seen);
        }).join();
        waited += r.look().unread != 0;
        go = true;
        slow.join();
        r.settle();
        quiet_hour();
        r.settle();
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t right = 0;
    for (auto &f : s.frames) {
        if (f.late) named.push_back(f.hour);
        size_t told = 0, passed = 0;
        for (auto &e : f.events) { told += e.hook == FORECAST; passed += e.hook == PASSAGE; }
        for (int32_t hour : cut) {
            if (f.hour == hour) right += told == BEFORE && passed == 0;
            if (f.hour == hour + 1) right += told == BEHIND && passed == PASSED;
        }
    }
    check(waited == TURNS_HERE, "each hour was still unread as another thread looked: %d of %d", waited, (int)TURNS_HERE);
    check(right == 2 * cut.size() && s.lost == 0, "what a thread in no writer tells behind an hour's end stands in the next hour, and what it told before the end in this one: %zu of %zu hours are right", right, 2 * cut.size());
    check(named == expected, "a look in the middle of a change that began before the end makes the hour late, and no other look does: %zu named, %zu expected", named.size(), expected.size());
    check_session(s, v, 0);
    check_game();
}

static void numbered() {
    constexpr uint32_t TELLER = 5;
    constexpr int HOURS_HERE = 1500;
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::atomic<bool> stop{false};
    std::thread other([&] { while (!stop) in_a_batch([&] { for (int i = 0; i < 2000 && !stop; i++) decree(TELLER); }); });
    while (!truth.decreed[TELLER]) Sleep(0);
    for (int i = 0; i < HOURS_HERE; i++) quiet_hour();
    stop = true;
    other.join();
    r.settle();
    quiet_hour();
    r.settle();
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    uint64_t made = truth.decreed[TELLER], strange = 0, missing = 0, twice = 0;
    std::vector<uint32_t> told(made + 1);
    for (auto &f : s.frames) for (auto &e : f.events) {
        if (e.hook != DECREE || e.fields[0] != TELLER) continue;
        if (e.fields[1] && e.fields[1] <= made) told[e.fields[1]]++; else strange++;
    }
    for (uint64_t i = 1; i <= made; i++) { missing += !told[i]; twice += told[i] > 1; }
    check(made >= HOURS_HERE, "another thread's batches gave more orders than there are hours: %llu", made);
    check(!missing && !twice && !strange, "each of them is told once, whichever hour ended meanwhile: %llu missing, %llu twice, %llu that nobody gave, in %zu hours, %zu of them late", missing, twice, strange, v.frames, v.late);
    check(s.lost == 0, "and no hour is lost: %llu", s.lost);
    check_session(s, v, 0);
    check_game();
}

static void load_inside() {
    constexpr uint64_t SAVE = 4;
    Recorder r(dll, folder);
    game_world.wants_loads = 1;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    int32_t hour = 0;
    std::function<void()> loads = [] { game_world_load(&game_world, SAVE); };
    Commands nothing{[] {}, 0};
    in_a_batch([&] {
        game_hourly(&game_world, &nothing);
        note_hour();
        hour = game_world.hour;
        fort_does = &loads;
        build(DRILLED, 5, 1);
    });
    r.settle();
    for (int i = 0; i < 2; i++) { quiet_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    size_t halfway = 0;
    for (auto &f : s.frames) halfway += !f.loaded && f.hour == hour && f.halfway;
    check(s.lost == 0 && s.lost_to_load == 0 && halfway == 1, "a save that is loaded in the middle of a change takes no hour with it: %llu lost, %llu to a load, %zu read before it", s.lost, s.lost_to_load, halfway);
    check_game();
}

static void killed() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    std::atomic<bool> there{false};
    std::thread other([&] { in_a_batch([&] { enlist(3, 1); enlist(3, 1); there = true; Sleep(INFINITE); }); });
    while (!there) Sleep(0);
    Sleep(5);
    TerminateThread(other.native_handle(), 0);
    other.join();
    quiet_hour();
    quiet_hour();
    check(!r.has_stopped(), "a thread that is killed in its batch ends neither the game nor the recording");
}

static void never_over() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { quiet_hour([] { strike(0, truth.struck[0] + 1); }); r.settle(); }
    double longest = 0;
    std::vector<int32_t> expected;
    for (int turn = 0; turn < 6; turn++) {
        SRWLOCK lock = SRWLOCK_INIT;
        std::atomic<bool> there{false};
        AcquireSRWLockExclusive(&lock);
        std::function<void()> waits = [&] { there = true; AcquireSRWLockExclusive(&lock); ReleaseSRWLockExclusive(&lock); };
        std::function<void()> circles = [&] { there = true; while (!TryAcquireSRWLockExclusive(&lock)) YieldProcessor(); ReleaseSRWLockExclusive(&lock); };
        std::thread writer([&] {
            auto stuck = [&] { stock_does = turn % 3 == 2 ? &circles : &waits; };
            if (turn % 3 == 0) { stuck(); set_stock(QUIET_ROW, 5000, 0); } else in_a_batch([&] { enlist(3, 1); stuck(); enlist(QUIET_ROW, 5000); });
        });
        while (!there) Sleep(0);
        quiet_hour();
        expected.push_back(game_world.hour);
        double from = exactly();
        quiet_hour();
        longest = (std::max)(longest, exactly() - from);
        ReleaseSRWLockExclusive(&lock);
        writer.join();
        r.settle();
        for (int i = 0; i < 2; i++) { quiet_hour(); r.settle(); }
    }
    check(r.leave(), "called off, done and gone");
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    size_t named = 0;
    for (auto &f : s.frames) named += f.halfway && std::find(expected.begin(), expected.end(), f.hour) != expected.end();
    check(s.lost == 0, "a writer that waits for what the thread of the next update holds never comes out, and no hour is lost for it: %llu", s.lost);
    check(named == expected.size(), "each of those hours says that it was read in the middle of a change: %zu of %zu, and %zu are late", named, expected.size(), v.late);
    check(longest < 200000, "the game waits for a moment and goes on: %.1f ms at the longest", longest / 1e3);
    check_session(s, v, 0);
    check_game();
}

const std::vector<Scenario> busy_scenarios = {
    {L"busy-full", [] { hours_beside({20, 0, 1, 1, 4, 4, 41000, 1800, 300}); }},
    {L"busy-four", [] { hours_beside({3, 3, 1, 1, 4, 4, 41000, 1800, 600}); }},
    {L"busy-probe", [] { hours_beside(asked_for()); }},
    {L"starved", starved}, {L"under-way", [] { under_way(true); }}, {L"under-way-idle", [] { under_way(false); }}, {L"never-over", never_over},
    {L"nested", nested}, {L"looked-at", looked_at}, {L"looked-outside", looked_outside}, {L"numbered", numbered}, {L"load-inside", load_inside}, {L"killed", killed}};
