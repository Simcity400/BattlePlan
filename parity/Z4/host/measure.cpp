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

constexpr int CALLS = 4000, ROUNDS = 41, THREADS = 4, KINDS = 9;
static const char *const names[KINDS] = {"looks, one event", "writes, marks a row", "writes, one event", "batch", "noted, marks a row", "noted, takes 2, tells", "noted, tells", "noted, reads later", "noted by the C frame"};
static void call_many(int kind, uint32_t thread) {
    static const std::function<void()> nothing = [] {};
    Commands commands{nothing, 1};
    Country *country = &game_world.countries[thread];
    static Seal seal = {0, 1, 2, 3};
    static Seal *held = &seal;
    if (kind == 8) { for (int i = 0; i < CALLS; i++) game_enlist(country, 1, 0); return; }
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

constexpr int COLD_KINDS = 5, COLD_ROUNDS = 150;
static const char *const cold_names[COLD_KINDS] = {"looks, one event", "writes, marks a row", "noted, marks a row", "noted, reads later", "noted by the C frame"};
static void call_once(int kind, Country *country) {
    if (kind == 0) game_forecast(country, 0.5f);
    if (kind == 1) game_set_stock(country, 1, 0);
    if (kind == 2 || kind == 4) game_enlist(country, 1, 0);
    if (kind == 3) game_settle(country, 0, 1, 2, 3, 4);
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
        if (kind == 4) one.run(); else game_batch(&one);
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
