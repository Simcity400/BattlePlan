/* What one hooked call costs: the same calls without hooks and with them, on one thread and on four at once. */
#include "recorder.h"
#include <algorithm>

static double now_ns() { LARGE_INTEGER t, f; QueryPerformanceCounter(&t); QueryPerformanceFrequency(&f); return (double)t.QuadPart * 1e9 / (double)f.QuadPart; }
/* How much of the processor everything else uses, in percent. */
static double load() {
    auto sum = [](FILETIME t) { return (double)((uint64_t)t.dwHighDateTime << 32 | t.dwLowDateTime); };
    FILETIME idle[2], kernel[2], user[2];
    GetSystemTimes(&idle[0], &kernel[0], &user[0]);
    Sleep(300);
    GetSystemTimes(&idle[1], &kernel[1], &user[1]);
    double all = sum(kernel[1]) - sum(kernel[0]) + sum(user[1]) - sum(user[0]);
    return 100 * (1 - (sum(idle[1]) - sum(idle[0])) / all);
}

constexpr int CALLS = 4000, ROUNDS = 41, THREADS = 4, KINDS = 4;
static const char *const names[KINDS] = {"looks, one event", "writes, marks a row", "writes, one event", "batch"};
static void call_many(int kind, uint32_t thread) {
    static const std::function<void()> nothing = [] {};
    Commands commands{nothing, 1};
    Country *country = &game_world.countries[thread];
    for (int i = 0; i < CALLS; i++) {
        if (kind == 0) game_forecast(country, 0.5f);
        if (kind == 1) game_set_stock(country, 1, 0);
        if (kind == 2) game_strike(thread, (uint64_t)i, 1.5, 0.5f, 3, 5, 6);
        if (kind == 3) game_batch(&commands);
    }
}
/* Nanoseconds for each call, the middle of many rounds. An hour in between takes the events away. */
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

void measure(Recorder &r) {
    double busy = load(), plain[KINDS][2], hooked[KINDS][2];
    for (int k = 0; k < KINDS; k++) for (int many = 0; many < 2; many++) plain[k][many] = cost(k, many ? THREADS : 1, false);
    check(r.attach(), "ready");
    play_hour();
    for (int k = 0; k < KINDS; k++) for (int many = 0; many < 2; many++) hooked[k][many] = cost(k, many ? THREADS : 1, true);
    check(r.leave(), "called off, done and gone");
    busy = (busy + load()) / 2;
    for (int k = 0; k < KINDS; k++)
        printf("COST %-20s one thread %6.1f ns (%5.1f without the hook)   four threads %6.1f ns (%5.1f)\n", names[k], hooked[k][0] - plain[k][0], plain[k][0], hooked[k][1] - plain[k][1], plain[k][1]);
    printf("COST the processor was %.0f%% busy with other things\n", busy);
}
