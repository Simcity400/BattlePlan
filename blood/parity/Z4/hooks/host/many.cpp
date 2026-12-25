#include "host.h"
#include <algorithm>
#include <atomic>
#include <thread>

constexpr size_t MANY = 170, FAMILIES = 56, PAGE = 4096;
constexpr int DRIVER = 48, WAITING = 45, BUSY = 2, ROUNDS = 15;
static const uint8_t function_bytes[] = {0x55, 0x53, 0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xc4, 0x28, 0x5f, 0x5e, 0x5b, 0x5d, 0x89, 0xc8, 0xc3};

static int64_t now() { LARGE_INTEGER t; QueryPerformanceCounter(&t); return t.QuadPart; }
static double milliseconds(int64_t ticks) { LARGE_INTEGER f; QueryPerformanceFrequency(&f); return (double)ticks * 1e3 / (double)f.QuadPart; }
static double busy_with_others() {
    auto sum = [](FILETIME t) { return (double)((uint64_t)t.dwHighDateTime << 32 | t.dwLowDateTime); };
    FILETIME idle[2], kernel[2], user[2];
    GetSystemTimes(&idle[0], &kernel[0], &user[0]);
    Sleep(500);
    GetSystemTimes(&idle[1], &kernel[1], &user[1]);
    return 100 * (1 - (sum(idle[1]) - sum(idle[0])) / (sum(kernel[1]) - sum(kernel[0]) + sum(user[1]) - sum(user[0])));
}

static int64_t first_stop, stood;
static std::atomic<int> stopped, together;
static int let_go;
static DWORD WINAPI timed_stop(HANDLE thread) { if (!stopped++) { first_stop = now(); together = 0; } together++; return SuspendThread(thread); }
static DWORD WINAPI timed_start(HANDLE thread) { DWORD before = ResumeThread(thread); if (!--stopped && together > 1) { stood += now() - first_stop; let_go++; } return before; }

struct Todays {
    struct One { HANDLE thread; int own; bool raised; };
    std::vector<One> held;
    explicit Todays(const std::vector<std::thread> &threads) { for (auto &t : threads) held.push_back({((std::thread &)t).native_handle(), 0, false}); }
    double swap(Bytes code, size_t count, bool publish) {
        static CONTEXT where;
        int64_t begin = now();
        for (auto &one : held) SuspendThread(one.thread);
        for (auto &one : held) {
            one.own = GetThreadPriority(one.thread);
            one.raised = SetThreadPriority(one.thread, THREAD_PRIORITY_TIME_CRITICAL);
            where.ContextFlags = CONTEXT_CONTROL;
            GetThreadContext(one.thread, &where);
        }
        for (size_t family = 0; family < FAMILIES; family++) {
            size_t from = family * count / FAMILIES, to = (family + 1) * count / FAMILIES;
            if (from == to) continue;
            DWORD before;
            for (size_t i = from; i < to; i++) VirtualProtect(code + i * PAGE, 16, PAGE_EXECUTE_READWRITE, &before);
            for (size_t i = from; i < to; i++) memset(code + i * PAGE, publish ? 0x90 : 0xcc, 5);
            FlushInstructionCache(GetCurrentProcess(), nullptr, 0);
            for (size_t i = from; i < to; i++) VirtualProtect(code + i * PAGE, 16, PAGE_EXECUTE_READ, &before);
        }
        for (auto &one : held) { if (one.raised) SetThreadPriority(one.thread, one.own); ResumeThread(one.thread); }
        return milliseconds(now() - begin);
    }
};

static bool tells_who_sleeps() {
    static const auto ask = (LONG(NTAPI *)(HANDLE, int, void *, ULONG, ULONG *))GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationThread");
    uint8_t scheduled[80];
    ULONG64 cycles;
    return ask(GetCurrentThread(), 40, scheduled, sizeof scheduled, nullptr) >= 0 && QueryThreadCycleTime(GetCurrentThread(), &cycles);
}
static double middle(std::vector<double> &times) { std::sort(times.begin(), times.end()); return times[times.size() / 2]; }

void place_many(Dll &dll) {
    Bytes code = (Bytes)VirtualAlloc(nullptr, MANY * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE), other = (Bytes)VirtualAlloc(nullptr, MANY * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    for (size_t i = 0; i < MANY; i++) memcpy(code + i * PAGE, function_bytes, sizeof function_bytes);
    DWORD before;
    VirtualProtect(code, MANY * PAGE, PAGE_EXECUTE_READ, &before);
    VirtualProtect(other, MANY * PAGE, PAGE_EXECUTE_READ, &before);
    HANDLE never = CreateEventA(nullptr, TRUE, FALSE, nullptr);
    std::atomic<bool> stop{false};
    std::vector<std::thread> threads;
    for (int i = 0; i < DRIVER + WAITING; i++) threads.emplace_back([&] { WaitForSingleObject(never, INFINITE); });
    for (int i = 0; i < DRIVER; i++) SetThreadPriority(threads[(size_t)i].native_handle(), THREAD_PRIORITY_IDLE);
    for (int i = 0; i < BUSY; i++) threads.emplace_back([&] { while (!stop) YieldProcessor(); });
    Sleep(300);
    Import suspend(dll, "SuspendThread", timed_stop);
    Import resume(dll, "ResumeThread", timed_start);
    printf("TIME the processor is %.0f%% busy\n", busy_with_others());
    double most = 0, most_today = 0;
    for (size_t count : {(size_t)1, (size_t)8, MANY}) {
        Family family(dll);
        bool ok = true;
        for (size_t i = 0; i < count; i++) {
            Landing landing{dll.address("hooks_keep_lightly"), 0, 0, 0, i, 0};
            Placed placed;
            char why[256] = "";
            Bytes at = code + i * PAGE;
            if (!dll.add(family.handle, Inline, (uint64_t)at, at, 16, &landing, &placed, why, sizeof why)) { ok = false; printf("INFO hook %zu: %s\n", i, why); }
        }
        std::vector<double> ours, todays;
        let_go = -2 * ROUNDS;
        Todays way(threads);
        for (int round = 0; round < 2 * ROUNDS; round++) {
            bool publish = round % 2 == 0;
            stood = 0;
            ok &= family.settle(publish) == Done;
            ours.push_back(milliseconds(stood));
            for (size_t i = 0; i < count; i++) ok &= (code[i * PAGE] == 0xe9) == publish;
            todays.push_back(way.swap(other, count, publish));
            Sleep(10);
        }
        ok &= family.close() == 0;
        double ours_middle = middle(ours), todays_middle = middle(todays);
        most = max(most, ours_middle);
        most_today = max(most_today, todays_middle);
        check(ok, "%zu hooks are placed and taken out again, %d times, each time in one stop", count, ROUNDS);
        printf("TIME %3zu hooks, %zu threads: the game stands %.3f ms (longest %.3f, with the %d stops that were let go), today's way %.3f ms (longest %.3f)\n", count, threads.size(), ours_middle, ours.back(), let_go, todays_middle, todays.back());
    }
    if (tells_who_sleeps()) check(most < 31, "that takes less than two ticks of the clock, however many hooks there are: %.3f ms", most);
    else check(most < 1.2 * most_today, "where nobody tells who sleeps everybody is asked, and the game stands no longer than for today's way: %.3f and %.3f ms", most, most_today);
    stop = true;
    SetEvent(never);
    for (auto &thread : threads) thread.join();
}
