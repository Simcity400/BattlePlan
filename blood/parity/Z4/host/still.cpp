#include "scenarios.h"
#include <memory>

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
        if (sscanf(progress.c_str() + at + strlen(what), " stops=%llu total_us=%llu longest_us=%llu let_go=%llu", &one.stops, &one.total, &one.longest, &one.let_go) != 4) return {};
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
    printf("NOTE %s: to take them out it stood for %.2f ms at the longest and %.2f ms in all, in %llu stops\n", where, out.longest / 1e3, out.total / 1e3, out.stops);
    check(out.told && out.lines == 3 && out.stops - out.let_go == 3, "they are taken out in three stops: the hour, the others, the worlds");
    check_left(r, nullptr, has(r.status(), "\"batch_publication\":\"proven\"") ? "proven" : "unproven");
    check(game.keeps_priorities(), "each thread still has its own priority");
    processor->end();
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
void hold_the_attach(Recorder &r, const std::function<void()> &meanwhile) {
    HANDLE lock = CreateFileW((r.replay + L"\\finalize.lock").c_str(), GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    r.prepare({});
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
static std::atomic<DWORD> in_the_queue;
static LONG NTAPI queued_question(HANDLE thread, int what, void *out, ULONG size, ULONG *written) {
    LONG answer = real_question(thread, what, out, size, written);
    if (what == SCHEDULED && answer >= 0 && GetThreadId(thread) == in_the_queue) memcpy((uint8_t *)out + STATE, &READY, sizeof READY);
    return answer;
}
static void queued() {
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

constexpr DWORD SILENT_MS = 400;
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
    check(missed < SILENT_MS * 1000 / 2 && placed.longest < SILENT_MS * 1000 / 2, "the game goes on long before that is over: it missed %.1f ms of %lu", missed / 1e3, SILENT_MS);
    check(!r.wait_ready() && r.wait_done() && r.wait_gone(), "called off, the attach gives up, and the DLL leaves");
    std::string why = r.file(L"bin\\collector.error.txt");
    check(has(why, "recording cancelled while hooks were placed") && original.same(), "it says why, and nothing was changed: %s", why.c_str());
    check(game.keeps_priorities(), "each thread has its own priority again");
    check(r.attach() && r.leave(), "a later try works");
    check_left(r, nullptr);
    check(game.end(), "each thread of the game goes on");
    check_game();
}

const std::vector<Scenario> still_scenarios = {{L"still-full", [] { full(false); }}, {L"still-limited", [] { full(true); }}, {L"still-late", [] { late(false); }}, {L"still-late-list", [] { late(true); }}, {L"still-woken", woken}, {L"still-classes", between_classes}, {L"still-queued", queued}, {L"still-asleep", left_asleep}, {L"still-reading", [] { reading(false); }}, {L"still-reading-limited", [] { reading(true); }}};
