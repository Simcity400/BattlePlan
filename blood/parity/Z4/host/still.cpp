#include "scenarios.h"
#include <memory>
#include <mutex>

constexpr ULONGLONG BURNS_MS = 50000;
int burn(DWORD parent, DWORD times) {
    HANDLE game = OpenProcess(SYNCHRONIZE, FALSE, parent);
    SYSTEM_INFO computer;
    GetSystemInfo(&computer);
    for (DWORD i = 0; i < times * computer.dwNumberOfProcessors; i++) std::thread([] { for (;;) YieldProcessor(); }).detach();
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    WaitForSingleObject(game, (DWORD)BURNS_MS);
    ExitProcess(0);
}
struct FullProcessor {
    PROCESS_INFORMATION child{};
    explicit FullProcessor(const std::wstring &what) {
        wchar_t self[MAX_PATH * 4];
        GetModuleFileNameW(nullptr, self, ARRAYSIZE(self));
        std::wstring line = L"\"" + std::wstring(self) + L"\" " + what + L" " + std::to_wstring(GetCurrentProcessId());
        STARTUPINFOW start{};
        start.cb = sizeof start;
        check(CreateProcessW(nullptr, line.data(), nullptr, nullptr, FALSE, NORMAL_PRIORITY_CLASS, nullptr, nullptr, &start, &child), "the processor gets more to do than it can");
        Sleep(500);
    }
    void end() {
        if (!child.hProcess) return;
        TerminateProcess(child.hProcess, 0);
        WaitForSingleObject(child.hProcess, INFINITE);
        CloseHandle(child.hProcess);
        CloseHandle(child.hThread);
        child = {};
    }
    bool still_burns() const { return child.hProcess && WaitForSingleObject(child.hProcess, 0) == WAIT_TIMEOUT; }
    ~FullProcessor() { end(); }
};

struct Likeness {
    static constexpr int DRIVER = 48, POOL = 30, WAITING = 12, FRAME = 12;
    std::atomic<bool> stop{false};
    std::atomic<int> left{0}, woken{0};
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr), done = CreateEventW(nullptr, FALSE, FALSE, nullptr), port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, nullptr, 0, 0);
    SRWLOCK lock = SRWLOCK_INIT;
    CONDITION_VARIABLE wakes = CONDITION_VARIABLE_INIT;
    int work = 0;
    std::vector<std::pair<HANDLE, int>> own;
    std::vector<std::thread> threads;

    template <class F> void start(int priority, F run) {
        threads.emplace_back([this, run] { run(); woken++; });
        SetThreadPriority(threads.back().native_handle(), priority);
        own.emplace_back(threads.back().native_handle(), priority);
    }
    void serve() {
        AcquireSRWLockExclusive(&lock);
        while (!stop) {
            if (!work) { SleepConditionVariableSRW(&wakes, &lock, INFINITE, 0); continue; }
            work--;
            ReleaseSRWLockExclusive(&lock);
            for (int i = 0; i < 2000; i++) YieldProcessor();
            if (--left == 0) SetEvent(done);
            AcquireSRWLockExclusive(&lock);
        }
        ReleaseSRWLockExclusive(&lock);
    }
    void frame() {
        left = FRAME;
        AcquireSRWLockExclusive(&lock);
        work = FRAME;
        ReleaseSRWLockExclusive(&lock);
        WakeAllConditionVariable(&wakes);
        WaitForSingleObject(done, INFINITE);
        Sleep(8);
    }
    void wait_for_something(int kind) {
        DWORD bytes;
        ULONG_PTR key;
        OVERLAPPED *what;
        if (kind == 0) GetQueuedCompletionStatus(port, &bytes, &key, &what, INFINITE);
        else while (!stop) { if (kind == 1) Sleep(20); else WaitForSingleObject(never, 50); }
    }
    explicit Likeness(int never_sleep) {
        for (int i = 0; i < DRIVER; i++) start(THREAD_PRIORITY_IDLE, [this] { WaitForSingleObject(never, INFINITE); });
        for (int i = 0; i < POOL; i++) start(i % 2 ? THREAD_PRIORITY_BELOW_NORMAL : THREAD_PRIORITY_NORMAL, [this] { serve(); });
        for (int i = 0; i < WAITING; i++) start(THREAD_PRIORITY_NORMAL, [this, i] { wait_for_something(i % 3); });
        for (int i = 0; i < never_sleep; i++) start(THREAD_PRIORITY_NORMAL, [this] { while (!stop) YieldProcessor(); });
        start(THREAD_PRIORITY_NORMAL, [this] { while (!stop) frame(); });
        Sleep(300);
    }
    HANDLE busy_one() { return threads[DRIVER + POOL + WAITING].native_handle(); }
    bool keeps_priorities() const {
        for (auto &[thread, priority] : own) if (GetThreadPriority(thread) != priority) return false;
        return true;
    }
    bool end() {
        stop = true;
        SetEvent(never);
        for (int i = 0; i < WAITING; i++) PostQueuedCompletionStatus(port, 0, 0, nullptr);
        bool all = wait_until([&] { WakeAllConditionVariable(&wakes); SetEvent(done); return woken == (int)threads.size(); }, 30000);
        for (auto &thread : threads) if (all) thread.join(); else thread.detach();
        threads.clear();
        return all;
    }
};

struct Heart {
    std::atomic<bool> stop{false};
    std::atomic<ULONGLONG> longest{0};
    std::thread thread{[this] {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        for (ULONGLONG last = microseconds(); !stop;) {
            Sleep(1);
            ULONGLONG now = microseconds();
            if (now - last > longest) longest = now - last;
            last = now;
        }
    }};
    ULONGLONG take() { return longest.exchange(0); }
    ~Heart() { stop = true; thread.join(); }
};

struct Stops { bool told = false; int lines = 0; unsigned long long at = 0, stops = 0, total = 0, longest = 0, let_go = 0; };
static unsigned long long time_at(const std::string &progress, size_t at) {
    size_t line = progress.rfind('\n', at);
    return strtoull(progress.c_str() + (line == std::string::npos ? 0 : line + 1), nullptr, 10);
}
static Stops stops_of(const std::string &progress, const char *what) {
    Stops all;
    for (size_t at = progress.find(what); at != std::string::npos; at = progress.find(what, at + 1)) {
        Stops one;
        unsigned long long let_go = 0;
        if (sscanf(progress.c_str() + at + strlen(what), " stops=%llu total_us=%llu longest_us=%llu let_go=%llu longest_let_go_us=%llu", &one.stops, &one.total, &one.longest, &one.let_go, &let_go) != 5) return {};
        if ((one.let_go == 0) != (let_go == 0)) return {};
        one.longest = max(one.longest, let_go);
        all.at = time_at(progress, at);
        all.told = true;
        all.lines++;
        all.stops += one.stops;
        all.total += one.total;
        all.longest = max(all.longest, one.longest);
        all.let_go += one.let_go;
    }
    return all;
}

static unsigned long long took_to_end(const std::string &progress) {
    size_t from = progress.find(" detach_requested"), to = progress.rfind(" done");
    return from == std::string::npos || to == std::string::npos || to < from ? ~0ull : time_at(progress, to) - time_at(progress, from);
}

static ULONGLONG longest_stop() {
    DWORD adjustment, tick = 0;
    BOOL disabled;
    GetSystemTimeAdjustment(&adjustment, &tick, &disabled);
    return 3 * tick / 10;
}
static bool raising_works() {
    bool works = false;
    std::thread([&] { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL); works = GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_TIME_CRITICAL; }).join();
    return works;
}
static bool limit_priorities() {
    HANDLE job = CreateJobObjectW(nullptr, nullptr);
    JOBOBJECT_BASIC_LIMIT_INFORMATION limits{};
    limits.LimitFlags = JOB_OBJECT_LIMIT_PRIORITY_CLASS;
    limits.PriorityClass = NORMAL_PRIORITY_CLASS;
    return SetInformationJobObject(job, JobObjectBasicLimitInformation, &limits, sizeof limits) && AssignProcessToJobObject(job, GetCurrentProcess());
}

constexpr DWORD LONG_ENOUGH = 200000;
static void full(bool limited) {
    const char *where = limited ? "limited" : "free";
    if (limited) check(limit_priorities(), "the game lies in a job that limits its priority class");
    check(raising_works() == !limited, "raising a thread %s here", limited ? "says yes and does nothing" : "works");
    Likeness game(limited ? 0 : 2);
    Heart heart;
    Recorder r(dll, folder);
    std::unique_ptr<FullProcessor> processor;
    hold_the_attach(r, [&] { processor = std::make_unique<FullProcessor>(limited ? L"burn 1" : L"burn 3"); heart.take(); });
    ULONGLONG from = microseconds();
    bool ready = r.wait_ready(LONG_ENOUGH);
    ULONGLONG took = microseconds() - from, missed = heart.take();
    check(processor->still_burns(), "ready before the processor had time again");
    std::string progress = r.file(L"progress");
    Stops placed = stops_of(progress, "hooks_placed");
    size_t ready_at = progress.find(" ready");
    unsigned long long looks = ready_at == std::string::npos ? ~0ull : time_at(progress, ready_at) - placed.at;
    check(ready && is_hooked(), "ready on a full computer, with %zu threads in the game", game.own.size());
    if (!ready) printf("INFO %s\n", r.file(L"bin\\collector.error.txt").c_str());
    check(placed.told && placed.stops - placed.let_go == 1 && (limited || !placed.let_go), "all hooks are placed in one stop: %llu stops, %llu of them let go", placed.stops, placed.let_go);
    printf("NOTE %s: the game stood for %.2f ms at the longest and %.2f ms in all, attaching took %.0f ms, %llu ms of it to look for calls under way, and the first in line missed %.2f ms\n", where, placed.longest / 1e3, placed.total / 1e3, took / 1e3, looks, missed / 1e3);
    check(looks < (limited ? 20000 : 1000), "nobody waits for the driver's threads while they are looked at one by one: %llu ms", looks);
    if (limited) {
        check(placed.total < 1000000 && placed.total < placed.stops * 20000, "though nobody can be raised it stands only for moments: %.2f ms in %llu stops", placed.total / 1e3, placed.stops);
    } else {
        check(placed.longest < longest_stop() && missed < 2 * longest_stop(), "it stands no longer than three ticks of the clock (%llu us), by our count and by its own", longest_stop());
    }
    check(game.keeps_priorities(), "each thread has its own priority again");
    SetEvent(r.detach);
    check(r.wait_done(LONG_ENOUGH) && r.wait_gone(LONG_ENOUGH) && (limited || processor->still_burns()), "called off, done and gone, on a full computer");
    Stops out = stops_of(r.file(L"progress"), "hooks_taken_out");
    printf("NOTE %s: to take them out it stood for %.2f ms at the longest and %.2f ms in all, in %llu stops, %llu of them let go; the end took %llu ms\n", where, out.longest / 1e3, out.total / 1e3, out.stops, out.let_go, took_to_end(r.file(L"progress")));
    check(out.told && out.lines == 3 && out.stops - out.let_go == 3, "they are taken out in three stops: the hour, the others, the worlds");
    check_left(r, nullptr, has(r.status(), "\"batch_publication\":\"proven\"") ? "proven" : "unproven");
    check(game.keeps_priorities(), "each thread still has its own priority");
    processor->end();
    check(game.end(), "each thread of the game goes on");
    check_game();
}

constexpr int RECORDINGS = 3;
constexpr unsigned long long SOON_MS = 2000;
static void many() {
    Likeness game(2);
    for (int i = 0; i < RECORDINGS; i++) {
        Recorder r(dll, folder);
        ULONGLONG from = GetTickCount64();
        bool ready = r.attach();
        ULONGLONG took = GetTickCount64() - from;
        check(ready && is_hooked() && r.reads(), "ready, with %zu threads in the game", game.own.size());
        Stops placed = stops_of(r.file(L"progress"), "hooks_placed");
        check(r.leave(), "called off, done and gone");
        std::string progress = r.file(L"progress");
        Stops out = stops_of(progress, "hooks_taken_out");
        printf("NOTE to begin took %llu ms, with %llu stops, %llu of them let go, %.1f ms in all; to end took %llu ms, with %llu stops, %llu of them let go, %.1f ms in all\n",
            took, placed.stops, placed.let_go, placed.total / 1e3, took_to_end(progress), out.stops, out.let_go, out.total / 1e3);
        if (took_to_end(progress) >= SOON_MS + 4 * out.total / 1000) printf("INFO %s\n", progress.substr(progress.find(" ready")).c_str());
        check(out.lines == 3 && took_to_end(progress) < SOON_MS + 4 * out.total / 1000, "whoever ends the recording doesn't wait long for it: %llu ms, and the game stood %.1f ms of them", took_to_end(progress), out.total / 1e3);
        check_left(r, nullptr);
    }
    check(game.keeps_priorities(), "each thread has its own priority again");
    check(game.end(), "each thread of the game goes on");
    check_game();
}

static decltype(&SuspendThread) real_suspend;
static std::atomic<HANDLE> sleeper{nullptr};
static std::atomic<bool> is_up{false};
static HANDLE wakes;
alignas(16) static CONTEXT awake;
static DWORD WINAPI waking_suspend(HANDLE thread) {
    HANDLE own = sleeper;
    if (own && GetThreadId(thread) == GetThreadId(own)) {
        sleeper = nullptr;
        SetEvent(wakes);
        while (!is_up) Sleep(1);
        real_suspend(own);
        awake.ContextFlags = CONTEXT_FULL;
        GetThreadContext(own, &awake);
        CONTEXT there = awake;
        there.Rip = (DWORD64)(void *)game_forecast + 1;
        SetThreadContext(own, &there);
    }
    return real_suspend(thread);
}
void hold_the_attach(Recorder &r, const std::function<void()> &meanwhile, Recorder::Lies lies) {
    HANDLE lock = CreateFileW((r.replay + L"\\finalize.lock").c_str(), GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    r.prepare(lies);
    r.inject();
    check(wait_until([&] { return has(r.file(L"progress"), " sites_located "); }), "attaching");
    meanwhile();
    CloseHandle(lock);
}
static void woken() {
    std::atomic<bool> stop{false};
    wakes = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::thread thread([&] { WaitForSingleObject(wakes, INFINITE); is_up = true; while (!stop) YieldProcessor(); });
    Recorder r(dll, folder);
    hold_the_attach(r, [&] { replace_import(r.module, "SuspendThread", waking_suspend, real_suspend); sleeper = thread.native_handle(); });
    bool ready = r.wait_ready();
    check(ready && !sleeper && is_up, "ready although a thread that slept woke just before it was stopped");
    check(original.same(FORECAST) && !original.same(STRIKE) && has(r.status(), "\"family\":\"forecasts\",\"site\":\"forecast\",\"stage\":\"publication\""), "it stands in the bytes of one hook, so that one isn't placed");
    SetThreadContext(thread.native_handle(), &awake);
    ResumeThread(thread.native_handle());
    stop = true;
    thread.join();
    check(r.reads(), "captures may begin");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_game();
}

static bool tells_who_sleeps() {
    static const auto ask = (LONG(NTAPI *)(HANDLE, int, void *, ULONG, ULONG *))GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationThread");
    uint8_t scheduled[80];
    ULONG64 cycles;
    return ask(GetCurrentThread(), 40, scheduled, sizeof scheduled, nullptr) >= 0 && QueryThreadCycleTime(GetCurrentThread(), &cycles);
}
static DWORD longer_than_a_stop(DWORD silence_ms) { return tells_who_sleeps() ? silence_ms : 4000; }
constexpr int SLEEPERS = 40;
static decltype(&GetThreadContext) plain_context;
static DWORD sleeping[SLEEPERS];
static std::atomic<int> times_asked[SLEEPERS];
static BOOL WINAPI counting_context(HANDLE thread, CONTEXT *context) {
    DWORD id = GetThreadId(thread);
    for (int i = 0; i < SLEEPERS; i++) if (sleeping[i] == id) times_asked[i]++;
    return plain_context(thread, context);
}
using ThreadQuestion = LONG(NTAPI *)(HANDLE, int, void *, ULONG, ULONG *);
static ThreadQuestion real_question;
static decltype(&QueryThreadCycleTime) real_cycles;
constexpr int SCHEDULED = 40, STATE = 68;
constexpr uint32_t READY = 1;
struct Asleep { bool is_known, has_run; uint8_t scheduled[80]; ULONG64 cycles; };
static Asleep since_the_first_look[SLEEPERS];
static Asleep *sleeper_of(HANDLE thread) {
    DWORD id = GetThreadId(thread);
    for (int i = 0; i < SLEEPERS; i++) if (sleeping[i] == id) return &since_the_first_look[i];
    return nullptr;
}
static LONG NTAPI question_without_a_turn(HANDLE thread, int what, void *out, ULONG size, ULONG *written) {
    Asleep *sleeper = what == SCHEDULED ? sleeper_of(thread) : nullptr;
    if (!sleeper) return real_question(thread, what, out, size, written);
    if (!sleeper->is_known) {
        LONG answer = real_question(thread, what, out, size, written);
        memcpy(sleeper->scheduled, out, sizeof sleeper->scheduled);
        memcpy(sleeper->scheduled + STATE, &READY, sizeof READY);
        sleeper->is_known = true;
        return answer;
    }
    memcpy(out, sleeper->scheduled, sizeof sleeper->scheduled);
    return 0;
}
static BOOL WINAPI cycles_without_a_turn(HANDLE thread, ULONG64 *cycles) {
    Asleep *sleeper = sleeper_of(thread);
    if (!sleeper) return real_cycles(thread, cycles);
    if (!sleeper->has_run) sleeper->has_run = real_cycles(thread, &sleeper->cycles) != 0;
    *cycles = sleeper->cycles;
    return TRUE;
}
static void left_asleep() {
    if (!tells_who_sleeps()) { printf("NOT RUN who sleeps isn't asked: nobody tells here who sleeps, so everybody is asked (still-untold)\n"); return; }
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::vector<std::thread> sleepers;
    for (DWORD &id : sleeping) {
        sleepers.emplace_back([&] { WaitForSingleObject(never, INFINITE); });
        id = GetThreadId(sleepers.back().native_handle());
    }
    Sleep(300);
    Recorder r(dll, folder);
    hold_the_attach(r, [&] {
        replace_import(r.module, "GetThreadContext", counting_context, plain_context);
        replace_import(r.module, "NtQueryInformationThread", question_without_a_turn, real_question);
        replace_import(r.module, "QueryThreadCycleTime", cycles_without_a_turn, real_cycles);
    });
    bool ready = r.wait_ready();
    int asked = 0;
    for (auto &times : times_asked) asked += times != 0;
    check(ready && asked == 0, "who sleeps needn't say where he stands, neither in the stop nor behind it: %d of %d were asked", asked, SLEEPERS);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    SetEvent(never);
    for (auto &sleeper : sleepers) sleeper.join();
    check_game();
}
constexpr LONG NOT_IMPLEMENTED = (LONG)0xc0000002;
constexpr DWORD A_QUESTION_MS = 2, LONG_SILENCE_MS = 4000;
static LONG NTAPI untold_question(HANDLE thread, int what, void *out, ULONG size, ULONG *written) { return what == SCHEDULED ? NOT_IMPLEMENTED : real_question(thread, what, out, size, written); }
static BOOL WINAPI untold_cycles(HANDLE, ULONG64 *) { SetLastError(ERROR_CALL_NOT_IMPLEMENTED); return FALSE; }
static std::atomic<DWORD> slowest;
static BOOL WINAPI slow_answer(HANDLE thread, CONTEXT *context) {
    if (GetThreadId(thread) == slowest) Sleep(LONG_SILENCE_MS);
    for (ULONGLONG t = microseconds(); microseconds() - t < A_QUESTION_MS * 1000;) SwitchToThread();
    return plain_context(thread, context);
}
static void untold() {
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::vector<std::thread> sleepers;
    for (int i = 0; i < SLEEPERS; i++) sleepers.emplace_back([&] { WaitForSingleObject(never, INFINITE); });
    Sleep(300);
    Recorder r(dll, folder);
    Player player;
    hold_the_attach(r, [&] {
        replace_import(r.module, "NtQueryInformationThread", untold_question, real_question);
        replace_import(r.module, "QueryThreadCycleTime", untold_cycles, real_cycles);
        replace_import(r.module, "GetThreadContext", slow_answer, plain_context);
    });
    bool ready = r.wait_ready(LONG_ENOUGH);
    Stops placed = stops_of(r.file(L"progress"), "hooks_placed");
    check(ready && is_hooked() && r.reads(), "all hooks are placed though nobody tells who sleeps, and each of %d threads takes %lu ms to say where it stands", SLEEPERS, A_QUESTION_MS);
    check(placed.told && placed.stops - placed.let_go == 1 && placed.let_go < 3, "they were asked one by one before, so the stop got the time it needs: %.1f ms at the longest, %llu stops were too short", placed.longest / 1e3, placed.let_go);
    player.play(50);
    check(r.leave(), "called off, done and gone");
    Stops out = stops_of(r.file(L"progress"), "hooks_taken_out");
    check(out.told && out.lines == 3 && out.stops - out.let_go == 3, "so do those in which they go: %llu stops, %llu of them too short", out.stops, out.let_go);
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.torn + v.stale + v.broken_hours + v.numbers == 0 && v.frames > 10, "%zu frames are right", v.frames);
    slowest = GetThreadId(sleepers[0].native_handle());
    Recorder again(dll, folder + L"\\again");
    hold_the_attach(again, [&] {
        replace_import(again.module, "NtQueryInformationThread", untold_question, real_question);
        replace_import(again.module, "QueryThreadCycleTime", untold_cycles, real_cycles);
        replace_import(again.module, "GetThreadContext", slow_answer, plain_context);
    });
    bool told = wait_until([&] { std::string progress = again.file(L"progress"); size_t first = progress.find("game_let_go"); return first != std::string::npos && progress.find("game_let_go", first + 1) != std::string::npos; });
    SetEvent(again.detach);
    told &= wait_until([&] { return has(again.file(L"progress"), "hooks_placed"); });
    slowest = 0;
    placed = stops_of(again.file(L"progress"), "hooks_placed");
    check(told && placed.let_go > 1 && placed.longest < LONG_SILENCE_MS * 1000 / 2, "one who doesn't answer for long is not waited for, however often we try: the game stood %.1f ms at the longest in %llu stops, he was silent for %lu", placed.longest / 1e3, placed.stops, LONG_SILENCE_MS);
    check(again.wait_done() && again.wait_gone(), "done and gone");
    SetEvent(never);
    for (auto &sleeper : sleepers) sleeper.join();
    player.end();
    check_game();
}
static std::atomic<int> held_now;
static decltype(&ResumeThread) real_resume;
static DWORD WINAPI counted_suspend(HANDLE thread) { DWORD before = real_suspend(thread); held_now += before != (DWORD)-1; return before; }
static DWORD WINAPI counted_resume(HANDLE thread) { DWORD before = real_resume(thread); held_now -= before != (DWORD)-1; return before; }
static BOOL WINAPI slow_together(HANDLE thread, CONTEXT *context) {
    if (held_now > 1) for (ULONGLONG t = microseconds(); microseconds() - t < A_QUESTION_MS * 1000;) SwitchToThread();
    return plain_context(thread, context);
}
static void together() {
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::vector<std::thread> sleepers;
    for (int i = 0; i < SLEEPERS; i++) sleepers.emplace_back([&] { WaitForSingleObject(never, INFINITE); });
    Sleep(300);
    Recorder r(dll, folder);
    hold_the_attach(r, [&] {
        replace_import(r.module, "NtQueryInformationThread", untold_question, real_question);
        replace_import(r.module, "QueryThreadCycleTime", untold_cycles, real_cycles);
        replace_import(r.module, "SuspendThread", counted_suspend, real_suspend);
        replace_import(r.module, "ResumeThread", counted_resume, real_resume);
        replace_import(r.module, "GetThreadContext", slow_together, plain_context);
    });
    bool ready = r.wait_ready(LONG_ENOUGH);
    Stops placed = stops_of(r.file(L"progress"), "hooks_placed");
    check(ready && is_hooked() && r.reads() && placed.stops - placed.let_go == 1, "threads that answer more slowly together than one alone get twice the time after each stop that was too short, until it is enough: %llu stops, %llu of them let go", placed.stops, placed.let_go);
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    std::string progress = r.file(L"progress");
    Stops out = stops_of(progress, "hooks_taken_out");
    check(out.told && out.lines == 3 && out.let_go == 0 && took_to_end(progress) < SOON_MS + 4 * out.total / 1000, "what the stops of the beginning have shown still holds at the end: %llu of %llu were let go, and it took %llu ms", out.let_go, out.stops, took_to_end(progress));
    check_left(r, nullptr);
    SetEvent(never);
    for (auto &one : sleepers) one.join();
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
constexpr DWORD LONG_STOP_MS = 22;
constexpr int IN_THE_WAY_FOR = 5;
static std::atomic<DWORD> comes_and_goes;
static std::atomic<int> looks_at_him;
static BOOL WINAPI context_of_one_who_comes(HANDLE thread, CONTEXT *context) {
    BOOL answer = plain_context(thread, context);
    if (GetThreadId(thread) != comes_and_goes) return answer;
    for (ULONGLONG t = microseconds(); microseconds() - t < LONG_STOP_MS * 1000;) SwitchToThread();
    if (looks_at_him++ < IN_THE_WAY_FOR) context->Rip = (DWORD64)(void *)game_strike + 1;
    return answer;
}
static void coming_and_going() {
    std::atomic<bool> stop{false};
    std::thread one([&] { while (!stop) YieldProcessor(); });
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 5; i++) { play_hour(); r.settle(); }
    replace_import(r.module, "GetThreadContext", context_of_one_who_comes, plain_context);
    comes_and_goes = GetThreadId(one.native_handle());
    SetEvent(r.detach);
    bool gone = r.wait_done() && r.wait_gone();
    check(gone, "somebody who comes and goes is not taken for one who stays, though a stop takes %lu ms and few fit into five seconds: he was asked %d times", LONG_STOP_MS, looks_at_him.load());
    stop = true;
    one.join();
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
static std::atomic<DWORD> in_the_queue;
static LONG NTAPI queued_question(HANDLE thread, int what, void *out, ULONG size, ULONG *written) {
    LONG answer = real_question(thread, what, out, size, written);
    if (what == SCHEDULED && answer >= 0 && GetThreadId(thread) == in_the_queue) memcpy((uint8_t *)out + STATE, &READY, sizeof READY);
    return answer;
}
static void queued() {
    if (!tells_who_sleeps()) { printf("NOT RUN a thread that waits for its turn: nobody tells here who does\n"); return; }
    check(limit_priorities() && !raising_works(), "the game lies in a job where nobody can be raised");
    std::atomic<bool> stop{false};
    std::thread stuck([&] { while (!stop) YieldProcessor(); });
    Recorder r(dll, folder);
    hold_the_attach(r, [&] {
        replace_import(r.module, "NtQueryInformationThread", queued_question, real_question);
        in_the_queue = GetThreadId(stuck.native_handle());
    });
    check(wait_until([&] { return has(r.file(L"progress"), "game_let_go"); }), "a thread waits for its turn, and may stand anywhere");
    Sleep(1000);
    check(!has(r.file(L"progress"), "hooks_placed"), "as long as it does no hook is placed");
    in_the_queue = 0;
    bool ready = r.wait_ready(LONG_ENOUGH);
    Stops placed = stops_of(r.file(L"progress"), "hooks_placed");
    check(ready && is_hooked(), "once it has its turn they are");
    check(placed.let_go > 1 && placed.total < placed.stops * 5000, "nobody waits for a thread that waits for its turn: %llu stops, %.2f ms each", placed.stops, (double)placed.total / 1e3 / (double)max(placed.stops, 1ull));
    stop = true;
    stuck.join();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr, has(r.status(), "\"batch_publication\":\"proven\"") ? "proven" : "unproven");
    check_game();
}

static unsigned long long number_after(const std::string &text, const char *name) {
    size_t at = text.find(name);
    return at == std::string::npos ? ~0ull : strtoull(text.c_str() + at + strlen(name), nullptr, 10);
}
static void reading(bool limited) {
    if (limited) check(limit_priorities() && !raising_works(), "the game lies in a job where nobody can be raised");
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    if (!limited) {
        for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
        r.rehearse(AT_READ, WAIT, 1);
        quiet_hour();
        check(wait_until([&] { return r.reached(AT_READ) != 0; }), "a capture is under way");
        Look l = r.look();
        check(l.gate && l.reader_priority >= THREAD_PRIORITY_NORMAL, "behind the closed gate the reader is no slower than the game: %lld", l.reader_priority);
        r.rehearse(AT_READ, NOTHING, 0);
        r.settle();
    }
    FullProcessor processor(L"burn 3");
    ULONGLONG longest = 0;
    for (int i = 0; i < 15; i++) {
        quiet_hour();
        ULONGLONG from = microseconds();
        r.settle();
        longest = max(longest, microseconds() - from);
    }
    check(processor.still_burns() && longest < 3000000, "on a full computer an hour is read soon, though nobody waits for it: after %.0f ms at the latest", longest / 1e3);
    for (int i = 0; i < 200; i++) play_hour();
    r.settle();
    processor.end();
    r.settle_status();
    std::string status = r.status();
    unsigned long long beside = number_after(status, "\"beside\":"), waited = number_after(status, "\"writer_wait_max_ns\":");
    check(limited ? beside == 0 : beside > 0, "%s", limited ? "the game's own thread reads, for a reader couldn't be raised" : "the hours are read beside the game");
    check(waited < 2000000000ull, "none of the game's threads waits long for the reader: %.1f ms at the longest", (double)waited / 1e6);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

static decltype(&GetThreadPriority) real_priority;
static int WINAPI priority_between_classes(HANDLE thread) {
    int priority = real_priority(thread);
    return priority == THREAD_PRIORITY_ABOVE_NORMAL ? THREAD_PRIORITY_BELOW_NORMAL : priority;
}
static void between_classes() {
    Recorder r(dll, folder);
    hold_the_attach(r, [&] { replace_import(r.module, "GetThreadPriority", priority_between_classes, real_priority); });
    check(r.wait_ready() && r.reads(), "ready while somebody changes the game's priority class");
    for (int i = 0; i < 10; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    Verdict v = judge(s);
    check(v.held == 0 && v.frames == 10, "a priority that reads wrong for a moment costs nobody the reader: %zu of %zu captures held the game", v.held, v.frames);
    check_session(s, v, 0);
    check_game();
}

static const DWORD SILENT_MS = longer_than_a_stop(400);
static decltype(&GetThreadContext) real_context;
static std::atomic<DWORD> silent;
static std::atomic<int> asked;
static std::atomic<bool> slow_list, next_is_slow;
static BOOL WINAPI slow_context(HANDLE thread, CONTEXT *context) {
    if (GetThreadId(thread) == silent) { asked++; if (slow_list) next_is_slow = true; else Sleep(SILENT_MS); }
    return real_context(thread, context);
}
using NextThread = LONG(NTAPI *)(HANDLE, HANDLE, ACCESS_MASK, ULONG, ULONG, HANDLE *);
static NextThread real_next;
static LONG NTAPI slow_next(HANDLE process, HANDLE thread, ACCESS_MASK access, ULONG attributes, ULONG flags, HANDLE *next) {
    if (next_is_slow.exchange(false)) Sleep(SILENT_MS);
    return real_next(process, thread, access, attributes, flags, next);
}
static void late(bool in_the_list) {
    slow_list = in_the_list;
    Likeness game(1);
    Heart heart;
    Recorder r(dll, folder);
    hold_the_attach(r, [&] {
        replace_import(r.module, "GetThreadContext", slow_context, real_context);
        replace_import(r.module, "NtGetNextThread", slow_next, real_next);
        silent = GetThreadId(game.busy_one());
        heart.take();
    });
    bool tries = wait_until([&] { std::string progress = r.file(L"progress"); size_t first = progress.find("game_let_go"); return first != std::string::npos && progress.find("game_let_go", first + 1) != std::string::npos; });
    check(tries && !has(r.file(L"progress"), "hooks_placed"), "it tries again, and says so each time");
    SetEvent(r.detach);
    bool told = wait_until([&] { return has(r.file(L"progress"), "hooks_placed"); });
    ULONGLONG missed = heart.take();
    silent = 0;
    Stops placed = stops_of(r.file(L"progress"), "hooks_placed");
    check(told && asked > 0 && placed.stops > 1 && placed.let_go == placed.stops, "%s: each of %llu stops ends without it", in_the_list ? "the last look for new threads takes too long" : "a thread doesn't say where it stands", placed.stops);
    ULONGLONG most = SILENT_MS * 1000 / 2;
    check(missed < most && placed.longest < most, "the game goes on long before that is over: it missed %.1f ms of %lu", missed / 1e3, SILENT_MS);
    check(!r.wait_ready() && r.wait_done() && r.wait_gone(), "called off, the attach gives up, and the DLL leaves");
    std::string why = r.file(L"bin\\collector.error.txt");
    check(has(why, "recording cancelled while hooks were placed") && original.same(), "it says why, and nothing was changed: %s", why.c_str());
    check(game.keeps_priorities(), "each thread has its own priority again");
    check(r.attach() && r.leave(), "a later try works");
    check_left(r, nullptr);
    check(game.end(), "each thread of the game goes on");
    check_game();
}

struct FirstInLine {
    std::atomic<bool> stop{false};
    std::atomic<ULONGLONG> calls{0}, longest{0}, slow{0};
    std::thread thread{[this] {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        for (; !stop; Sleep(1)) {
            ULONGLONG from = microseconds();
            set_stock(QUIET_ROW, 1, 0);
            ULONGLONG took = microseconds() - from;
            calls++;
            slow += took > 20000;
            if (took > longest) longest = took;
        }
    }};
    ~FirstInLine() { if (thread.joinable()) { stop = true; thread.join(); } }
};
struct InTheWay {
    std::atomic<bool> stop{false};
    std::atomic<bool> is_up{false};
    std::thread thread;
    HANDLE handle;
    alignas(16) CONTEXT own{}, there{};
    explicit InTheWay(const void *at, void (*first)() = nullptr) : thread([this, first] { if (first) first(); is_up = true; while (!stop) YieldProcessor(); }), handle(thread.native_handle()) {
        while (!is_up) Sleep(1);
        SuspendThread(handle);
        own.ContextFlags = CONTEXT_FULL;
        GetThreadContext(handle, &own);
        there = own;
        there.Rip = (DWORD64)at;
        SetThreadContext(handle, &there);
    }
    void leaves() { SetThreadContext(handle, &own); }
    ~InTheWay() { leaves(); ResumeThread(handle); stop = true; thread.join(); }
};
static const DWORD MUTE_MS = longer_than_a_stop(1500);
static std::atomic<DWORD> mute, counted;
static std::atomic<int> times_mute, times_counted;
static std::atomic<ULONGLONG> spoke_at, longest_pause;
static BOOL WINAPI mute_context(HANDLE thread, CONTEXT *context) {
    if (GetThreadId(thread) == mute) {
        if (times_mute++) longest_pause = max(longest_pause.load(), GetTickCount64() - spoke_at);
        Sleep(MUTE_MS);
        spoke_at = GetTickCount64();
    }
    if (GetThreadId(thread) == counted) times_counted++;
    return real_context(thread, context);
}
struct Mute {
    std::atomic<bool> stop{false};
    std::thread thread{[this] { while (!stop) YieldProcessor(); }};
    void begin() { mute = GetThreadId(thread.native_handle()); }
    ~Mute() { mute = 0; stop = true; thread.join(); }
};
static void late_out() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    Mute busy;
    replace_import(r.module, "GetThreadContext", mute_context, real_context);
    {
        FirstInLine first;
        busy.begin();
        SetEvent(r.detach);
        bool two = wait_until([&] { return times_mute == 2; });
        ULONGLONG longest = first.longest;
        check(two && longest < MUTE_MS * 1000 / 2, "who comes to the gate while a stop takes too long goes on with the rest of the game: a hooked call took %.1f ms at the longest, the stop %lu", longest / 1e3, MUTE_MS);
    }
    wait_until([&] { return times_mute == 3; });
    check(longest_pause < 2000, "somebody waits for the end, so the next try comes soon after a stop that took too long: after %llu ms", longest_pause.load());
    Sleep(100);
    r.rehearse(AT_READ, WAIT, 1);
    quiet_hour();
    bool reads = wait_until([&] { return r.reached(AT_READ) != 0; }, MUTE_MS / 2);
    mute = 0;
    Sleep(MUTE_MS + 200);
    check(reads && r.look().gate, "an hour that is read by the time such a stop ends keeps its gate shut");
    r.rehearse(AT_READ, NOTHING, 0);
    check(r.wait_done() && r.wait_gone(), "called off, done and gone");
    Stops out = stops_of(r.file(L"progress"), "hooks_taken_out");
    check(out.let_go >= (tells_who_sleeps() ? 3u : 2u), "%llu of %llu stops were let go", out.let_go, out.stops);
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
static void found_late(const InTheWay &somebody, DWORD longer_than_patience = 6500) {
    counted = GetThreadId(somebody.handle);
    ULONGLONG since = GetTickCount64();
    wait_until([&] { return times_mute > 0 && GetTickCount64() - since > longer_than_patience; });
    int late = times_mute, found = times_counted;
    wait_until([&] { return times_mute > late; });
    mute = 0;
    bool seen = wait_until([&] { return times_counted > found; });
    check(late > 0 && seen, "%d stops took too long, for more than %.1f seconds, and only then somebody is found in the way", late + 1, longer_than_patience / 1e3);
}
static void late_then_busy(bool out) {
    Recorder r(dll, folder);
    Mute busy;
    auto begins = [&] { replace_import(r.module, "GetThreadContext", mute_context, real_context); busy.begin(); };
    if (out) check(r.attach() && r.reads(), "ready");
    InTheWay somebody((const uint8_t *)(void *)game_hourly + 1);
    if (out) { begins(); SetEvent(r.detach); } else hold_the_attach(r, begins);
    found_late(somebody, out ? 6500 : 16500);
    std::thread later([&] { Sleep(1000); somebody.leaves(); });
    if (out) {
        check(r.wait_done() && r.wait_gone(), "somebody who stands in the way for a moment, after the threads didn't stop in time for six seconds, is waited for when the hooks go");
        later.join();
    } else {
        check(r.wait_ready(), "somebody who stands in the way for a moment, after the threads didn't stop in time for sixteen seconds, is waited for");
        later.join();
        check(r.leave(), "called off, done and gone");
    }
    check_left(r, nullptr);
    check_game();
}

static void late_then_inside() {
    Recorder r(dll, folder);
    Mute busy;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    r.rehearse(AT_RUNTIME, WAIT, TURNS + 2);
    SetEvent(r.detach);
    check(wait_until([&] { return r.reached(AT_RUNTIME) != 0; }) && original.same() && has(r.file(L"progress"), " spool_finished"), "called off, every hook is out, and nobody has looked yet whether somebody is in the DLL");
    InTheWay somebody((const void *)r.look_at);
    replace_import(r.module, "GetThreadContext", mute_context, real_context);
    busy.begin();
    r.rehearse(AT_RUNTIME, NOTHING, 0);
    found_late(somebody);
    std::thread later([&] { Sleep(1000); somebody.leaves(); });
    check(r.wait_done() && r.wait_gone(), "somebody who stands in the DLL for a moment, after the threads didn't stop in time for six seconds, is waited for");
    later.join();
    check_left(r, nullptr);
    check_game();
}

static void called_then_inside() {
    Recorder r(dll, folder);
    Mute busy;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    std::atomic<bool> go{false}, there{false};
    std::function<void()> wait = [&] { there = true; while (!go) Sleep(1); };
    std::thread caller([&] { stock_does = &wait; set_stock(QUIET_ROW, 1, 0); });
    while (!there) Sleep(1);
    r.rehearse(AT_RUNTIME, WAIT, TURNS + 2);
    SetEvent(r.detach);
    check(wait_until([&] { return r.reached(AT_RUNTIME) != 0; }) && original.same(), "called off, every hook is out, and a call is still under way");
    InTheWay somebody((const void *)r.look_at);
    replace_import(r.module, "GetThreadContext", mute_context, real_context);
    busy.begin();
    r.rehearse(AT_RUNTIME, NOTHING, 0);
    Sleep(300);
    check(times_mute == 0, "as long as it is, nobody looks");
    go = true;
    caller.join();
    found_late(somebody);
    std::thread later([&] { Sleep(1000); somebody.leaves(); });
    check(r.wait_done() && r.wait_gone(), "somebody who stands in the DLL for a moment has his own five seconds, and not what a call has left of them");
    later.join();
    check_left(r, nullptr);
    check_game();
}

static decltype(&CreateThread) real_create;
static decltype(&GetThreadId) real_id;
static std::mutex starts;
static std::vector<std::pair<HANDLE, DWORD>> collectors;
static std::atomic<DWORD> namesake;
static std::atomic<int> times_named;
static HANDLE WINAPI noted_create(LPSECURITY_ATTRIBUTES security, SIZE_T stack, LPTHREAD_START_ROUTINE run, LPVOID of, DWORD flags, LPDWORD id) {
    HANDLE thread = real_create(security, stack, run, of, flags, id), kept;
    if (thread && stack == 16 << 20 && DuplicateHandle(GetCurrentProcess(), thread, GetCurrentProcess(), &kept, SYNCHRONIZE, FALSE, 0)) { std::lock_guard guard(starts); collectors.emplace_back(kept, GetThreadId(thread)); }
    return thread;
}
static DWORD WINAPI id_of_one_that_ended(HANDLE thread) {
    DWORD id = real_id(thread);
    if (id != namesake) return id;
    std::lock_guard guard(starts);
    for (auto &[one, its] : collectors) if (WaitForSingleObject(one, 0) == WAIT_OBJECT_0) { times_named++; return its; }
    return id;
}
static void has_the_number_of_ours() {
    Recorder r(dll, folder);
    hold_the_attach(r, [&] { replace_import(r.module, "CreateThread", noted_create, real_create); });
    check(r.wait_ready() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    InTheWay somebody((const uint8_t *)(void *)game_strike + 1);
    replace_import(r.module, "GetThreadId", id_of_one_that_ended, real_id);
    namesake = GetThreadId(somebody.handle);
    SetEvent(r.detach);
    check(wait_until([&] { return times_named > 0 && original.same(FORECAST); }), "a thread of the game has the number that one of ours had, and the other hooks go");
    Sleep(1000);
    check(!original.same(STRIKE), "it is a thread of the game all the same: the bytes that it stands in stay as they are");
    somebody.leaves();
    check(r.wait_done() && r.wait_gone(), "once it is gone the hook goes too, and the DLL");
    check_left(r, nullptr);
    check_game();
}
static void one_of_ours_inside() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    InTheWay somebody((const void *)r.look_at, (void (*)())GetProcAddress(r.module, "core_enlist"));
    SetEvent(r.detach);
    check(!r.wait_done(2500) && has(r.file(L"progress"), " spool_finished") && original.same(), "the hooks go though a thread that counts as ours isn't stopped for them, but as long as it stands in the DLL that stays");
    somebody.leaves();
    check(r.wait_done() && r.wait_gone(), "once it is out the DLL goes");
    check_left(r, nullptr);
    check_game();
}

constexpr int BATCHERS = 3, ATTACHES = 4;
static void long_batches() {
    int proven = 0;
    for (int i = 0; i < ATTACHES; i++) {
        Recorder r(dll, folder);
        FullProcessor processor(L"burn 3");
        std::atomic<bool> stop{false};
        std::vector<std::thread> batchers;
        for (int t = 0; t < BATCHERS; t++) batchers.emplace_back([&] {
            Commands work{[&] {
                ULONG64 begun, now;
                LARGE_INTEGER from, at, second;
                QueryPerformanceFrequency(&second);
                QueryPerformanceCounter(&from);
                QueryThreadCycleTime(GetCurrentThread(), &begun);
                do { for (int k = 0; k < 1000; k++) YieldProcessor(); QueryThreadCycleTime(GetCurrentThread(), &now); QueryPerformanceCounter(&at); } while (now - begun < 40000000 && at.QuadPart - from.QuadPart < 5 * second.QuadPart);
            }, 1};
            while (!stop) game_batch(&work);
        });
        Sleep(200);
        check(r.attach() && r.reads(), "ready while %d threads are in long batches", BATCHERS);
        check(processor.still_burns(), "the computer was full all the time");
        stop = true;
        processor.end();
        for (auto &t : batchers) t.join();
        check(r.leave(), "called off, done and gone");
        proven += has(r.status(), "\"batch_publication\":\"proven\"");
    }
    check(proven == ATTACHES, "a thread that is looked at gets out of its batch all the same, so every batch is seen: %d of %d times", proven, ATTACHES);
    check_game();
}

static decltype(&WakeByAddressSingle) real_wake;
static decltype(&SetThreadPriority) real_set_priority;
static const Recorder *looked_at;
static DWORD closer;
static int wakes_seen, in_front, changes_seen;
static std::function<void()> when_the_reader_lowers;
static void WINAPI wake_seen(PVOID at) {
    if (GetCurrentThreadId() == closer) if (Look l = looked_at->look(); l.gate) { wakes_seen++; in_front += l.reader_priority == THREAD_PRIORITY_ABOVE_NORMAL; }
    real_wake(at);
}
static BOOL WINAPI priority_seen(HANDLE thread, int priority) {
    changes_seen += GetThreadId(thread) == closer;
    if (thread == GetCurrentThread() && GetCurrentThreadId() != closer && priority == THREAD_PRIORITY_NORMAL && when_the_reader_lowers) std::exchange(when_the_reader_lowers, nullptr)();
    return real_set_priority(thread, priority);
}
static void closing() {
    closer = GetCurrentThreadId();
    for (bool held : {false, true}) {
        Recorder r(dll, folder + (held ? L"\\held" : L"\\beside"));
        looked_at = &r;
        Recorder::Lies lies;
        if (held) { lies.fault = "acquisition"; lies.ordinal = 2; }
        check(r.attach(lies) && r.reads(), held ? "ready without a reader" : "ready");
        for (int i = 0; i < 3; i++) { quiet_hour(); r.settle(); }
        wakes_seen = in_front = changes_seen = 0;
        replace_import(r.module, "WakeByAddressSingle", wake_seen, real_wake);
        replace_import(r.module, "SetThreadPriority", priority_seen, real_set_priority);
        for (int i = 0; i < 20; i++) { quiet_hour(); r.settle(); }
        check(changes_seen == 0, "nobody changes the priority of the thread that plays the hours: %d times in 20 hours", changes_seen);
        if (!held) check(wakes_seen >= 20 && in_front == wakes_seen, "the reader goes before the game already when it is woken: %d of %d times", in_front, wakes_seen);
        closer = 0;
        check(r.leave(), "called off, done and gone");
        closer = GetCurrentThreadId();
    }
    check(GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_NORMAL, "and it has its own priority behind it");
    check_game();
}
static std::atomic<bool> has_lost, may_wake;
static void WINAPI wake_without_a_processor(PVOID at) {
    if (GetCurrentThreadId() == closer && looked_at->look().gate && !has_lost.exchange(true)) for (int ms = 0; !may_wake && ms < 20000; ms++) Sleep(1);
    real_wake(at);
}
static void lost_its_processor() {
    Recorder r(dll, folder);
    looked_at = &r;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    std::atomic<bool> through{false};
    replace_import(r.module, "WakeByAddressSingle", wake_without_a_processor, real_wake);
    std::thread game([] { closer = GetCurrentThreadId(); quiet_hour(); });
    bool shut = wait_until([] { return has_lost.load(); });
    std::thread other([&] { set_stock(QUIET_ROW, 1, 0); through = true; });
    check(shut && wait_until([&] { return through.load(); }, 5000), "when the one who shut the gate loses his processor before the reader is awake, whoever comes to the gate wakes it");
    may_wake = true;
    game.join();
    other.join();
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
constexpr DWORD64 STEPS = 0x100;
static std::atomic<DWORD> walks;
static std::atomic<int> steps_left, steps_done;
static std::atomic<bool> stands_there, goes_on;
static LONG CALLBACK step_by_step(EXCEPTION_POINTERS *what) {
    if (what->ExceptionRecord->ExceptionCode != (DWORD)EXCEPTION_SINGLE_STEP || GetCurrentThreadId() != walks) return EXCEPTION_CONTINUE_SEARCH;
    steps_done++;
    if (--steps_left > 0) { what->ContextRecord->EFlags |= STEPS; return EXCEPTION_CONTINUE_EXECUTION; }
    stands_there = true;
    while (!goes_on) Sleep(1);
    return EXCEPTION_CONTINUE_EXECUTION;
}
static void at_every_step() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    void *handler = AddVectoredExceptionHandler(1, step_by_step);
    int places = 0, asleep = 0, held_up = 0, first = 0;
    for (int at = 1; at < 5000 && !asleep && !held_up; at++) {
        r.rehearse(AT_READ, WAIT, 1);
        quiet_hour();
        if (!wait_until([&] { return r.reached(AT_READ) != 0; })) break;
        std::atomic<bool> through{false};
        std::thread other([&] { set_stock(QUIET_ROW, 1, 0); through = true; });
        wait_until([&] { return r.look().waiting == 1; });
        steps_left = at;
        steps_done = 0;
        stands_there = goes_on = false;
        std::thread walker([] {
            walks = GetCurrentThreadId();
            __writeeflags(__readeflags() | STEPS);
            set_stock(QUIET_ROW, 1, 0);
            __writeeflags(__readeflags() & ~STEPS);
        });
        int seen = -1;
        for (int same = 0; !stands_there && same < 50; Sleep(1)) { same = steps_done == seen ? same + 1 : 0; seen = steps_done; }
        asleep = !stands_there;
        r.rehearse(AT_READ, NOTHING, 0);
        if (stands_there) {
            places++;
            if (!wait_until([&] { return through.load(); }, 2000)) { held_up++; first = at; }
        }
        goes_on = true;
        walker.join();
        walks = 0;
        other.join();
        r.settle();
    }
    RemoveVectoredExceptionHandler(handler);
    check(places > 50 && asleep, "a thread on its way to sleep at the gate was stopped at each of its %d steps", places);
    check(!held_up, "wherever it lost its processor, the others go on when the gate opens: not behind step %d", first);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
static const void *gate_at;
static std::atomic<int> looks_at_the_gate, looks_too_early;
static std::atomic<bool> follows;
static bool names(const uint8_t *code, const void *what) {
    for (int at = 1; at < 8; at++) for (int behind : {0, 1, 4}) { int32_t distance; memcpy(&distance, code + at, sizeof distance); if (code + at + 4 + behind + distance == what) return true; }
    return false;
}
static bool finishes_stores(const uint8_t *code) {
    if (*code == 0xf0 || (code[0] == 0x0f && code[1] == 0xae && code[2] == 0xf0)) return true;
    if ((*code & 0xf0) == 0x40) code++;
    return (*code == 0x86 || *code == 0x87) && code[1] < 0xc0;
}
static LONG CALLBACK watch_the_order(EXCEPTION_POINTERS *what) {
    static bool has_finished;
    if (what->ExceptionRecord->ExceptionCode != (DWORD)EXCEPTION_SINGLE_STEP || GetCurrentThreadId() != walks) return EXCEPTION_CONTINUE_SEARCH;
    what->ContextRecord->EFlags |= STEPS;
    if (!follows) { what->ContextRecord->EFlags &= ~(DWORD)STEPS; return EXCEPTION_CONTINUE_EXECUTION; }
    auto code = (const uint8_t *)what->ContextRecord->Rip;
    bool is_inside = looked_at->look().inside != 0;
    has_finished = is_inside && (has_finished || finishes_stores(code));
    if (is_inside && names(code, gate_at)) { looks_at_the_gate++; looks_too_early += !has_finished; }
    return EXCEPTION_CONTINUE_EXECUTION;
}
static decltype(&FlushProcessWriteBuffers) real_flush;
static VOID WINAPI no_flush() {}
static void fences() {
    Recorder r(dll, folder);
    looked_at = &r;
    hold_the_attach(r, [&] { replace_import(r.module, "FlushProcessWriteBuffers", no_flush, real_flush); });
    check(r.wait_ready() && r.reads(), "ready where a flush of the write buffers does nothing");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    gate_at = (const void *)GetProcAddress(r.module, "core_gate");
    r.rehearse(AT_READ, WAIT, 1);
    quiet_hour();
    check(wait_until([&] { return r.reached(AT_READ) != 0; }), "an hour is read, and the gate is shut");
    void *handler = AddVectoredExceptionHandler(1, watch_the_order);
    std::thread walker([] {
        walks = GetCurrentThreadId();
        follows = true;
        __writeeflags(__readeflags() | STEPS);
        set_stock(QUIET_ROW, 1, 0);
        follows = false;
    });
    bool waits = wait_until([&] { return r.look().waiting == 1; });
    int shut = looks_at_the_gate;
    r.rehearse(AT_READ, NOTHING, 0);
    walker.join();
    RemoveVectoredExceptionHandler(handler);
    check(waits && shut > 0 && looks_at_the_gate > shut, "a writer was followed step by step to the shut gate, and through it when it opened: he looked at it %d times before and %d times behind", shut, looks_at_the_gate - shut);
    check(looks_too_early == 0, "each time he has finished his own stores before he looks at the gate: %d of %d times not", looks_too_early.load(), looks_at_the_gate.load());
    r.settle();
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}
static void hurried() {
    closer = GetCurrentThreadId();
    Recorder r(dll, folder);
    looked_at = &r;
    check(r.attach() && r.reads(), "ready");
    for (int i = 0; i < 3; i++) { play_hour(); r.settle(); }
    std::thread waiter;
    std::atomic<bool> between{false}, may_go{false};
    replace_import(r.module, "SetThreadPriority", priority_seen, real_set_priority);
    when_the_reader_lowers = [&] {
        between = true;
        while (!may_go) Sleep(1);
    };
    r.rehearse(AT_TELL, WAIT, 1);
    quiet_hour();
    bool caught = wait_until([&] { return between.load(); });
    quiet_hour();
    waiter = std::thread([] { quiet_hour(); });
    bool waits = wait_until([&] { return r.look().waiting != 0 && r.look().reader_priority == THREAD_PRIORITY_ABOVE_NORMAL; });
    may_go = true;
    bool tells = wait_until([&] { return r.reached(AT_TELL) != 0; });
    Look l = r.look();
    check(caught && waits && tells && l.waiting && l.reader_priority == THREAD_PRIORITY_ABOVE_NORMAL, "a reader that gives its priority up while an update waits for what it tells takes it again: %lld", l.reader_priority);
    r.rehearse(AT_TELL, NOTHING, 0);
    waiter.join();
    r.settle();
    check(wait_until([&] { return r.look().reader_priority == THREAD_PRIORITY_ABOVE_NORMAL; }, 5000), "and sleeps a step above the game again");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

constexpr int SECONDS_AT_THE_GATE = 30, CHANGERS = 8;
static void at_the_gate() {
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    ULONGLONG longest = 0, slow = 0, calls = 0, hours = 0;
    {
        FullProcessor processor(L"burn 3");
        std::atomic<bool> stop{false};
        std::vector<std::thread> changers;
        for (int i = 0; i < CHANGERS; i++) changers.emplace_back([&, i] { while (!stop) { set_stock((uint32_t)i, 1, 20); for (int k = 0; k < 500; k++) YieldProcessor(); } });
        Player player;
        FirstInLine first;
        Sleep(SECONDS_AT_THE_GATE * 1000);
        check(processor.still_burns(), "the computer was full all the time");
        longest = first.longest, slow = first.slow, calls = first.calls, hours = player.hours;
        processor.end();
        stop = true;
        for (auto &t : changers) t.join();
    }
    r.settle();
    r.settle_status();
    std::string status = r.status();
    printf("NOTE %llu hours, and one who is first in line changed something %llu times beside them: it took him %.1f ms at the longest, and more than 20 ms %llu times; the longest wait at the gate, with the way to a processor behind it, was %.1f ms\n", hours, calls, longest / 1e3, slow, (double)number_after(status, "\"writer_wait_max_ns\":") / 1e6);
    check(hours > 20 && longest < 100000, "nobody who has a processor waits long at the gate: %.1f ms at the longest", longest / 1e3);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    Session s = read_recording(r.replay).sessions.at(0);
    check_session(s, judge(s), 0);
    check_game();
}

const std::vector<Scenario> still_scenarios = {{L"still-gate", at_the_gate}, {L"still-late-out", late_out}, {L"still-late-then-busy", [] { late_then_busy(false); }}, {L"still-late-then-busy-out", [] { late_then_busy(true); }}, {L"still-late-then-inside", late_then_inside}, {L"still-call-then-inside", called_then_inside}, {L"still-batches", long_batches}, {L"still-closing", closing}, {L"still-hurried", hurried}, {L"still-lost", lost_its_processor}, {L"still-steps", at_every_step}, {L"still-full", [] { full(false); }}, {L"still-limited", [] { full(true); }}, {L"still-late", [] { late(false); }}, {L"still-late-list", [] { late(true); }}, {L"still-woken", woken}, {L"still-classes", between_classes}, {L"still-queued", queued}, {L"still-asleep", left_asleep}, {L"still-untold", untold}, {L"still-together", together}, {L"still-many", many}, {L"still-namesake", has_the_number_of_ours}, {L"still-ours-inside", one_of_ours_inside}, {L"still-fences", fences}, {L"still-comes-and-goes", coming_and_going}, {L"still-reading", [] { reading(false); }}, {L"still-reading-limited", [] { reading(true); }}};
