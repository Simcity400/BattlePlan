#include "recorder.h"
#include <algorithm>
#include <intrin.h>

static double now_ns() { LARGE_INTEGER t, f; QueryPerformanceCounter(&t); QueryPerformanceFrequency(&f); return (double)t.QuadPart * 1e9 / (double)f.QuadPart; }
static double load() {
    auto sum = [](FILETIME t) { return (double)((uint64_t)t.dwHighDateTime << 32 | t.dwLowDateTime); };
    FILETIME idle[2], kernel[2], user[2];
    GetSystemTimes(&idle[0], &kernel[0], &user[0]);
    Sleep(300);
    GetSystemTimes(&idle[1], &kernel[1], &user[1]);
    double all = sum(kernel[1]) - sum(kernel[0]) + sum(user[1]) - sum(user[0]);
    return 100 * (1 - (sum(idle[1]) - sum(idle[0])) / all);
}

static World nobody;
constexpr int CALLS = 4000, ROUNDS = 41, THREADS = 4, KINDS = 10;
static const char *const names[KINDS] = {"looks, one event", "writes, marks a row", "writes, one event", "batch", "noted, marks a row", "noted, takes 2, tells", "noted, tells", "noted, reads later", "noted by the C frame", "empty"};
static void call_many(int kind, uint32_t thread) {
    static const std::function<void()> nothing = [] {};
    Commands commands{nothing, 1};
    Country *country = &game_world.countries[thread];
    static Seal seal = {0, 1, 2, 3};
    static Seal *held = &seal;
    if (kind == 8) { for (int i = 0; i < CALLS; i++) game_enlist(country, 1, 0); return; }
    if (kind == 9) { for (int i = 0; i < CALLS; i++) game_levy(&nobody, 0); return; }
    if (kind > 3) {
        Commands all{[&] {
            for (int i = 0; i < CALLS; i++) {
                if (kind == 4) game_enlist(country, 1, 0);
                if (kind == 5) game_decree(thread, (uint64_t)i, 3, &held);
                if (kind == 6) game_enter_proclaim(country, i);
                if (kind == 7) game_settle(country, 0, 1, 2, 3, 4);
            }
        }, 1};
        game_batch(&all);
        return;
    }
    for (int i = 0; i < CALLS; i++) {
        if (kind == 0) game_forecast(country, 0.5f);
        if (kind == 1) game_set_stock(country, 1, 0);
        if (kind == 2) game_strike(thread, (uint64_t)i, 1.5, 0.5f, 3, 5, 6);
        if (kind == 3) game_batch(&commands);
    }
}
static double cost(int kind, int threads, bool hooked) {
    std::vector<double> rounds;
    for (int round = 0; round < ROUNDS; round++) {
        if (hooked && round % 4 == 0) { play_hour(); play_hour(); Sleep(2); }
        std::atomic<int> up{0};
        std::vector<double> each((size_t)threads);
        auto run = [&](uint32_t t) {
            up++;
            while (up < threads) YieldProcessor();
            double from = now_ns();
            call_many(kind, t);
            each[t] = (now_ns() - from) / CALLS;
        };
        std::vector<std::thread> others;
        for (int t = 1; t < threads; t++) others.emplace_back(run, (uint32_t)t);
        run(0);
        for (auto &t : others) t.join();
        double sum = 0;
        for (double e : each) sum += e;
        rounds.push_back(sum / threads);
    }
    std::sort(rounds.begin(), rounds.end());
    return rounds[ROUNDS / 2];
}

// One call after the processor has forgotten the hook, its code and its data, as it has when the game comes to a function once an hour.
double through_a_tap(int i);
constexpr int COLD_KINDS = 7, COLD_ROUNDS = 150;
static const char *const cold_names[COLD_KINDS] = {"looks, one event", "writes, marks a row", "noted, marks a row", "noted, reads later", "noted by the C frame", "empty", "tap, looks"};
static void call_once(int kind, Country *country) {
    if (kind == 0) game_forecast(country, 0.5f);
    if (kind == 1) game_set_stock(country, 1, 0);
    if (kind == 2 || kind == 4) game_enlist(country, 1, 0);
    if (kind == 3) game_settle(country, 0, 1, 2, 3, 4);
    if (kind == 5) game_levy(&nobody, 0);
    if (kind == 6) through_a_tap(0);
}
static double cold_cost(int kind) {
    static std::vector<uint64_t> filler(64 << 17);
    std::vector<double> all;
    double tick = 0;
    { double from = now_ns(); uint64_t a = __rdtsc(); Sleep(20); tick = (now_ns() - from) / (double)(__rdtsc() - a); }
    for (int round = 0; round < COLD_ROUNDS; round++) {
        Commands one{[&] {
            for (size_t i = 0; i < filler.size(); i += 8) filler[i]++;
            _mm_mfence();
            uint64_t a = __rdtsc();
            _mm_lfence();
            call_once(kind, &game_world.countries[(round * 37) % QUIET_ROW]);
            _mm_lfence();
            all.push_back((double)(__rdtsc() - a) * tick);
        }, 1};
        if (kind >= 4) one.run(); else game_batch(&one);
        if (round % 25 == 0) { play_hour(); play_hour(); Sleep(1); }
    }
    std::sort(all.begin(), all.end());
    return all[all.size() / 2];
}

void measure(Recorder &r) {
    double busy = load(), plain[KINDS][2], hooked[KINDS][2];
    for (int k = 0; k < KINDS; k++) for (int many = 0; many < 2; many++) plain[k][many] = cost(k, many ? THREADS : 1, false);
    double cold[COLD_KINDS][2];
    for (int k = 0; k < COLD_KINDS; k++) cold[k][0] = cold_cost(k);
    check(r.attach(), "ready");
    play_hour();
    for (int k = 0; k < COLD_KINDS; k++) cold[k][1] = cold_cost(k);
    for (int k = 0; k < KINDS; k++) for (int many = 0; many < 2; many++) hooked[k][many] = cost(k, many ? THREADS : 1, true);
    check(r.leave(), "called off, done and gone");
    busy = (busy + load()) / 2;
    for (int k = 0; k < KINDS; k++)
        printf("COST %-20s one thread %6.1f ns (%5.1f without the hook)   four threads %6.1f ns (%5.1f)\n", names[k], hooked[k][0] - plain[k][0], plain[k][0], hooked[k][1] - plain[k][1], plain[k][1]);
    for (int k = 0; k < COLD_KINDS; k++) printf("COST cold: %-20s %7.0f ns with the hook, %7.0f without: %+.0f\n", cold_names[k], cold[k][1], cold[k][0], cold[k][1] - cold[k][0]);
    printf("COST the processor was %.0f%% busy with other things\n", busy);
}

// The shortest way through a hook against today's, by turns from round to round, in the DLL that takes turns. What the game's functions do has to be the same in each.
void stamps(Recorder &r) {
    constexpr int LIVE = 1, DEAF = 4, STAMP = 6, BARE = 7, SAME_CALLS = 1000, STAMP_ROUNDS = 40, STAMPED = 5;
    constexpr int turns[] = {LIVE, DEAF, STAMP, BARE}, note_bytes[STAMPED] = {64, 48, 64, 48, 48};
    static const char *const kinds_of[STAMPED] = {"looks, one event", "writes, marks a row", "writes, one event", "noted by the C frame", "tap, looks"};
    check(r.attach(), "ready");
    play_hour();
    auto turn_to = (uint64_t (*)(uint32_t))GetProcAddress(r.module, "core_turn_to");
    check(turn_to != nullptr, "this DLL takes turns");
    if (!turn_to) return;
    auto call = [](int kind, int i) -> double {
        Country *country = &game_world.countries[i % 4];
        static Seal seal = {0, 1, 2, 3};
        static Seal *held = &seal;
        (void)held;
        switch (kind) {
            case 0: return game_forecast(country, 0.5f);
            case 1: return (double)game_set_stock(country, 1, 0);
            case 2: return game_strike(0, (uint64_t)i, 1.5, 0.5f, 3, 5, 6);
            case 3: return (double)game_enlist(country, 1, 0);
            default: return through_a_tap(i);
        }
    };
    double tick = 0;
    { double from = now_ns(); uint64_t a = __rdtsc(); Sleep(20); tick = (now_ns() - from) / (double)(__rdtsc() - a); }
    int short_of = 0, notes_missing = 0;
    for (int kind = 0; kind < STAMPED; kind++) {
        std::vector<double> took[4];
        double answered[4] = {};
        for (int round = 0; round < STAMP_ROUNDS * 4; round++) {
            int arm = round % 4;
            if (!arm) { turn_to(LIVE); play_hour(); }
            for (int i = 0; i < 4; i++) game_world.countries[i].stock = 1000;
            uint64_t before = turn_to((uint32_t)turns[arm]);
            uint64_t a = __rdtsc();
            double sum = 0;
            for (int i = 0; i < SAME_CALLS; i++) sum += call(kind, i);
            took[arm].push_back((double)(__rdtsc() - a) * tick / SAME_CALLS);
            uint64_t wrote = (turn_to((uint32_t)turns[arm]) - before) & 0xffff;
            if (wrote != (turns[arm] == STAMP ? (uint64_t)(SAME_CALLS * note_bytes[kind]) & 0xffff : 0)) notes_missing++;
            if (round >= 4 && sum != answered[arm]) short_of++;
            answered[arm] = sum;
        }
        for (int arm = 1; arm < 4; arm++) if (answered[arm] != answered[0]) short_of++;
        for (auto &all : took) std::sort(all.begin(), all.end());
        printf("COST %-22s today %6.1f   silent %6.1f   shortest %6.1f   straight on %6.1f ns with the game's own\n", kinds_of[kind], took[0][STAMP_ROUNDS / 2], took[1][STAMP_ROUNDS / 2], took[2][STAMP_ROUNDS / 2], took[3][STAMP_ROUNDS / 2]);
    }
    double tapped = 0;
    for (int turn : turns) { turn_to((uint32_t)turn); tapped += through_a_tap(0) + through_a_tap(1); }
    check(tapped == 0, "behind a tap the game finds its registers, the flags and the vectors as they were, whichever way it goes");
    check(short_of == 0, "the game's functions answer the same whichever way a hook goes (%d rounds differ)", short_of);
    check(notes_missing == 0, "each call on the shortest way left its note, and none on the others (%d rounds differ)", notes_missing);
    std::atomic<bool> is_over{false};
    std::atomic<uint64_t> calls{0};
    std::vector<std::thread> others;
    for (int t = 0; t < 4; t++) others.emplace_back([&, t] { for (int i = t; !is_over; i++) { call(i % STAMPED, i); calls++; if (i % 64 == 0) Sleep(1); } });
    for (int i = 0; i < 400; i++) { turn_to((uint32_t)turns[i % 4]); Sleep(1); }
    is_over = true;
    for (auto &t : others) t.join();
    check(calls > 1000, "the way changed 400 times under four threads that call: %llu calls", (unsigned long long)calls);
    turn_to(LIVE);
    play_hour();
    check(r.leave(), "called off, done and gone");
}

// Our work beside the game in each of the ways of dll/native/beside.c, by turns: BATTLEPLAN_TURNS names them (run.py).
void beside(Recorder &r) {
    constexpr uint32_t NORMAL = 8, YIELD = 21, HOURS_READ = 72, BLOCKS = 40, NOTHING_TWICE = 2;
    check(r.attach(), "ready");
    auto sum = (uint64_t (*)(uint32_t, uint32_t))GetProcAddress(r.module, "core_turn_sum");
    check(sum != nullptr, "this DLL takes turns");
    if (!sum) return;
    for (uint32_t i = 0; i < HOURS_READ + BLOCKS * (YIELD - NORMAL + 1 + NOTHING_TWICE); i++) { play_hour(); Sleep(6); }
    int absent = 0, idle = 0;
    for (uint32_t kind = NORMAL; kind <= YIELD; kind++) {
        printf("INFO way %u: %llu hours, %llu thousandths of the work done, in %llu hours something\n", kind, sum(kind, 0), sum(kind, 1), sum(kind, 2));
        absent += sum(kind, 0) < BLOCKS / 2;
        idle += sum(kind, 2) == 0;
    }
    check(absent == 0, "each way had its turns (%d hadn't)", absent);
    check(idle == 0, "each way worked beside the game (%d didn't)", idle);
    check(sum(1, 0) > BLOCKS && sum(1, 2) == 0, "beside `nothing` nobody works: %llu hours, %llu with work", sum(1, 0), sum(1, 2));
    check(sum(NORMAL, 1) > 700, "a thread like the reader's gets its work done within the hour: %llu thousandths", sum(NORMAL, 1));
    check(r.leave(), "called off, done and gone");
}

static double cycles_ms() {
    static double each = [] {
        double best = 0;
        for (int i = 0; i < 50; i++) {
            ULONG64 a, b;
            QueryThreadCycleTime(GetCurrentThread(), &a);
            double from = now_ns();
            while (now_ns() - from < 4e6) YieldProcessor();
            QueryThreadCycleTime(GetCurrentThread(), &b);
            best = max(best, (double)(b - a) / (now_ns() - from));
        }
        return 1e-6 / best;
    }();
    ULONG64 c;
    QueryThreadCycleTime(GetCurrentThread(), &c);
    return (double)c * each;
}
static double middle(std::vector<double> &all, double at = 0.5) { std::sort(all.begin(), all.end()); return all.empty() ? 0 : all[(size_t)(at * (double)(all.size() - 1))]; }

struct Arm { std::vector<double> wall, work, wait; };
static uint64_t sink;
static void real_hour(Arm &arm, uint32_t calls, double leaves_ms) {
    static std::vector<Country> objects(4096);
    static uint32_t turn;
    turn++;
    for (size_t i = 0; i < objects.size(); i++) objects[i].row = (uint32_t)i % QUIET_ROW;
    double from = now_ns(), work = cycles_ms();
    Commands nothing{[] {}, 0};
    Commands update{[&] {
        for (uint64_t i = 0; i < game_world.bulk_lines; i++) sink += game_world.bulk[i * 64];
        for (uint64_t i = turn * 7 % 128; i < game_world.bulk_lines; i += 128) game_world.bulk[i * 64 + 16]++;
        for (uint32_t i = 0; i < calls; i++) game_enlist(&objects[(i * 2654435761u) >> 20], 1, 0);
        for (double t = now_ns(); now_ns() - t < 2e6;) YieldProcessor();
        game_hourly(&game_world, &nothing);
    }, 1};
    Commands next{[&] { set_stock(3, 1, 0); }, 1};
    game_batch(&update);
    double before = now_ns();
    while (now_ns() - before < leaves_ms * 1e6) YieldProcessor();
    before = now_ns();
    game_batch(&next);
    arm.wait.push_back((now_ns() - before) / 1e3);
    arm.wall.push_back((now_ns() - from) / 1e3);
    arm.work.push_back((cycles_ms() - work) * 1e3);
}
void measure_hours(Recorder &r) {
    constexpr int TURNS = 6, HOURS = 60;
    struct Size { uint32_t lines, calls; };
    double busy = load();
    printf("COST the processor was %.0f%% busy with other things\n", busy);
    for (Size size : {Size{0, 0}, Size{0, 1800}, Size{41000, 1800}, Size{320000, 1800}}) {
        static std::vector<uint8_t> bulk;
        bulk.assign((size_t)size.lines * 64 + 64, 1);
        for (double leaves : {0., 3.}) {
            Arm none, ours;
            uint64_t helped = 0;
            double shut = 0, captures = 0;
            for (int turn = 0; turn < TURNS; turn++) {
                bool order = turn % 2 != 0;
                for (int part = 0; part < 2; part++) {
                    bool is_ours = (part == 1) != order;
                    game_world.bulk = (uint8_t *)(((uintptr_t)bulk.data() + 63) & ~63ull);
                    game_world.bulk_lines = size.lines / 16 * 16;
                    if (is_ours) check(r.attach() && r.reads(), "ready");
                    Arm warm;
                    for (int i = 0; i < 10; i++) { real_hour(warm, size.calls, leaves); if (is_ours) r.settle(); }
                    for (int i = 0; i < HOURS; i++) real_hour(is_ours ? ours : none, size.calls, leaves);
                    if (is_ours) {
                        r.settle();
                        r.settle_status();
                        r.settle_status();
                        std::string status = r.status();
                        shut += atof(strstr(status.c_str(), "\"beside_ns\":") + 12);
                        captures += atof(strstr(status.c_str(), "\"beside\":") + 9) + atof(strstr(status.c_str(), "\"held\":") + 7);
                        helped += r.look().helped;
                        check(r.leave(), "gone");
                    }
                }
            }
            double wall[2], work[2], late[2];
            Arm *arms[2] = {&none, &ours};
            for (int i = 0; i < 2; i++) { late[i] = middle(arms[i]->wall, 0.95); wall[i] = middle(arms[i]->wall); work[i] = middle(arms[i]->work); }
            double wait = middle(ours.wait), longest = ours.wait.back(), alone = middle(none.wait);
            printf("COST an hour with %6u lines and %4u noted calls, %.0f ms left behind it: %7.1f us alone, %7.1f with the recorder: %+7.1f in the middle, %+8.1f at the 95th; the thread's own work %+7.1f us; the next batch %6.1f us (%5.1f alone), at the longest %8.1f; the gate was shut for %6.1f us; %llu jobs done by the game\n",
                size.lines, size.calls, leaves, wall[0], wall[1], wall[1] - wall[0], late[1] - late[0], work[1] - work[0], wait, alone, longest, shut / captures / 1e3, helped);
        }
    }
    game_world.bulk_lines = 0;
}
