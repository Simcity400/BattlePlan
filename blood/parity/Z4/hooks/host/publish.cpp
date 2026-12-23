#include "host.h"
#include <atomic>
#include <memory>
#include <set>
#include <thread>

static const HMODULE ntdll = GetModuleHandleA("ntdll.dll");
static const auto lock_loader = (NTSTATUS(NTAPI *)(ULONG, ULONG *, ULONG_PTR *))GetProcAddress(ntdll, "LdrLockLoaderLock");
static const auto unlock_loader = (NTSTATUS(NTAPI *)(ULONG, ULONG_PTR))GetProcAddress(ntdll, "LdrUnlockLoaderLock");
extern "C" uint32_t game_stored;

static int64_t now() { LARGE_INTEGER t; QueryPerformanceCounter(&t); return t.QuadPart; }
static double milliseconds(int64_t ticks) { LARGE_INTEGER f; QueryPerformanceFrequency(&f); return ticks * 1e3 / f.QuadPart; }

struct Originals {
    std::vector<std::vector<uint8_t>> bytes;
    Originals() { for (auto &site : sites) bytes.emplace_back(site.at, site.at + 16); }
    bool back() const { bool ok = true; for (size_t i = 0; i < sites.size(); i++) ok &= !memcmp(sites[i].at, bytes[i].data(), 16); return ok; }
};

/* Beats whenever a thread of the "game" gets anywhere. */
static std::atomic<uint64_t> heartbeat;

/* One thread of the "game", calling every hooked function and checking what comes back. */
struct Caller {
    std::vector<Probe> probes{sites.size()};
    std::vector<Object> objects{sites.size()};
    uint64_t rounds = 0, wrong = 0;
    Caller() { for (size_t i = 0; i < sites.size(); i++) prepare(probes[i], sites[i], objects[i]); }
    void round() {
        rounds++;
        for (size_t i = 0; i < sites.size(); i++) {
            Probe &p = probes[i];
            p.flag = p.kept[3] = 0;
            sites[i].enter(&p);
            wrong += p.continued != rounds || p.body != (sites[i].has_body() ? rounds : 0) || p.wrong != 0 || !has_stored(sites[i], p);
            wrong += p.entered != 0 && sites[i].kind != PushFrame && (p.returned != p.entered || (!sites[i].whole && p.result != 42));
            for (int pause = 0; pause < 300; pause++) YieldProcessor();
            heartbeat++;
        }
    }
};

/* What the process looks like while it stands still, seen from inside the swap. */
static volatile LONG heap_held, loader_held;
static int stopped_with_heap, stopped_with_loader, moving;
static int64_t first_stop, longest_stop;
static BOOL WINAPI look_and_flush(HANDLE process, const void *at, SIZE_T size) {
    stopped_with_heap += heap_held;
    stopped_with_loader += loader_held;
    uint64_t before = heartbeat;
    for (int i = 0; i < 1000; i++) YieldProcessor();
    moving += heartbeat != before;
    return FlushInstructionCache(process, at, size);
}
static DWORD WINAPI timed_stop(HANDLE thread) { if (!first_stop) first_stop = now(); return SuspendThread(thread); }
static DWORD WINAPI timed_start(HANDLE thread) {
    DWORD result = ResumeThread(thread);
    longest_stop = max(longest_stop, now() - first_stop);
    return result;
}

/* On a busy computer a thread that waits for a processor while it holds the loader lock would keep it from
   everyone else, so all who take a lock go before everyone else. In return they rest between two turns. */
static void go_first(HANDLE thread) { SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL); }
static void hold_heap(std::atomic<bool> &stop) {
    go_first(GetCurrentThread());
    while (!stop) {
        HeapLock(GetProcessHeap());
        heap_held = 1;
        for (int i = 0; i < 20000; i++) YieldProcessor();
        heap_held = 0;
        HeapUnlock(GetProcessHeap());
        Sleep(1);
    }
}
static void hold_loader(std::atomic<bool> &stop) {
    go_first(GetCurrentThread());
    while (!stop) {
        ULONG_PTR cookie;
        lock_loader(0, nullptr, &cookie);
        loader_held = 1;
        for (int i = 0; i < 20000; i++) YieldProcessor();
        loader_held = 0;
        unlock_loader(0, cookie);
        Sleep(1);
    }
}
static DWORD WINAPI live_briefly(void *) { free(malloc(100)); heartbeat++; return 0; }
static void start_threads(std::atomic<bool> &stop, std::atomic<uint64_t> &started) {
    while (!stop) {
        HANDLE thread = CreateThread(nullptr, 0, live_briefly, nullptr, CREATE_SUSPENDED, nullptr);
        go_first(thread);
        ResumeThread(thread);
        WaitForSingleObject(thread, INFINITE);
        CloseHandle(thread);
        started++;
    }
}

void publish_under_load(Dll &dll) {
    constexpr int threads = 8, cycles = 500, patience = 30000;
    Originals originals;
    auto counts = std::make_unique<uint64_t[]>(sites.size());
    Family family(dll);
    bool added = true;
    for (size_t i = 0; i < sites.size(); i++) added &= family.add(sites[i], dll.address("hooks_keep_lightly"), (uint64_t)&counts[i]);
    std::vector<Caller> callers(threads);
    std::atomic<bool> stop{false};
    std::atomic<uint64_t> started{0};
    /* A thread holds the loader lock while it starts, so all are up before the first swap stops anyone. */
    std::atomic<size_t> up{0};
    std::vector<std::thread> all;
    for (auto &caller : callers) all.emplace_back([&] { up++; while (!stop) caller.round(); });
    all.emplace_back([&] { up++; hold_heap(stop); });
    all.emplace_back([&] { up++; hold_loader(stop); });
    all.emplace_back([&] { up++; start_threads(stop, started); });
    while (up < all.size()) Sleep(1);
    int busy = 0, done = 0, swaps = 0;
    bool back = true;
    int64_t begin = now();
    {
        Import look(dll, "FlushInstructionCache", look_and_flush);
        Import suspend(dll, "SuspendThread", timed_stop);
        Import resume(dll, "ResumeThread", timed_start);
        auto seen_all = [&] { return stopped_with_heap && stopped_with_loader && started; };
        for (; swaps < cycles * 2 || swaps % 2 || (!seen_all() && milliseconds(now() - begin) < patience); swaps++) {
            bool publish = swaps % 2 == 0;
            Outcome outcome;
            do { first_stop = 0; outcome = family.swap(publish); busy += outcome == Busy; } while (outcome == Busy);
            done += outcome == Done;
            if (!publish) back &= originals.back();
        }
    }
    double seconds = milliseconds(now() - begin) / 1e3;
    stop = true;
    for (auto &thread : all) thread.join();
    uint64_t rounds = 0, wrong = 0, hooked = 0;
    for (auto &caller : callers) { rounds += caller.rounds; wrong += caller.wrong; for (auto &p : caller.probes) hooked += p.entered; }
    check(added && done == swaps, "%d publications and %d restorations of %zu sites in one family, in %.1f s", swaps / 2, swaps / 2, sites.size(), seconds);
    check(back, "every site had its first bytes back after every restoration");
    check(wrong == 0 && hooked > 0 && hooked < rounds * sites.size(), "%d threads made %llu calls meanwhile, %llu of them hooked, each with the game's own result", threads, rounds * sites.size(), hooked);
    check(stopped_with_heap > 0 && stopped_with_loader > 0, "a stopped thread held the process heap in %d and the loader lock in %d of %d swaps, and none hung", stopped_with_heap, stopped_with_loader, done);
    check(moving == 0, "nobody else ran during any of the %d swaps", done);
    check(started > 0, "%llu threads started and ended meanwhile", started.load());
    printf("     %d tries found a thread in the way; the longest stop took %.2f ms\n", busy, milliseconds(longest_stop));

    /* With the hooks standing, every call is counted exactly once. */
    std::vector<Caller> exact(threads);
    std::vector<std::thread> workers;
    bool published = family.settle(true) == Done;
    for (auto &caller : exact) workers.emplace_back([&] { for (int i = 0; i < 2000; i++) caller.round(); });
    for (auto &worker : workers) worker.join();
    bool counted = published;
    for (auto &caller : exact) for (size_t i = 0; i < sites.size(); i++) counted &= caller.wrong == 0 && (sites[i].kind == Tap || caller.probes[i].entered == 2000);
    check(counted && family.settle(false) == Done && originals.back() && family.close() == 0, "with the hooks standing, %d threads' calls are all counted, then the family goes", threads);
}

/* A log of every function the DLL imports and calls, written by a thunk in front of each. */
struct ImportLog {
    static constexpr int ROOM = 1 << 20;
    std::vector<const char *> names;
    std::unique_ptr<uint32_t[]> calls{new uint32_t[ROOM]};
    volatile uint64_t cursor = 0;
    explicit ImportLog(HMODULE module) {
        auto base = (Bytes)module;
        auto &directory = ((IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew))->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT];
        Bytes thunks = (Bytes)VirtualAlloc(nullptr, 1 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
        for (auto library = (IMAGE_IMPORT_DESCRIPTOR *)(base + directory.VirtualAddress); library->Name; library++) {
            auto names_at = (IMAGE_THUNK_DATA *)(base + library->OriginalFirstThunk);
            auto slots = (IMAGE_THUNK_DATA *)(base + library->FirstThunk);
            for (; names_at->u1.AddressOfData; names_at++, slots++) {
                MEMORY_BASIC_INFORMATION where;
                VirtualQuery((void *)slots->u1.Function, &where, sizeof where);
                if (!(where.Protect & (PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE))) continue;
                wrap(thunks, &slots->u1.Function, (const char *)((IMAGE_IMPORT_BY_NAME *)(base + names_at->u1.AddressOfData))->Name);
            }
        }
    }
    /* mov r11, &cursor; mov r10d, 1; lock xadd [r11], r10; mov r11, calls; mov dword [r11+r10*4], index; jmp original */
    void wrap(Bytes &at, ULONGLONG *slot, const char *name) {
        uint8_t code[] = {0x49, 0xbb, 0, 0, 0, 0, 0, 0, 0, 0, 0x41, 0xba, 1, 0, 0, 0, 0xf0, 0x4d, 0x0f, 0xc1, 0x13, 0x49, 0xbb, 0, 0, 0, 0, 0, 0, 0, 0, 0x43, 0xc7, 0x04, 0x93, 0, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0};
        uint64_t cursor_at = (uint64_t)&cursor, calls_at = (uint64_t)calls.get(), original = *slot;
        uint32_t index = (uint32_t)names.size();
        memcpy(code + 2, &cursor_at, 8);
        memcpy(code + 23, &calls_at, 8);
        memcpy(code + 35, &index, 4);
        memcpy(code + 45, &original, 8);
        memcpy(at, code, sizeof code);
        names.push_back(name);
        DWORD previous;
        VirtualProtect(slot, 8, PAGE_READWRITE, &previous);
        *slot = (uint64_t)at;
        VirtualProtect(slot, 8, previous, &previous);
        at += 64;
    }
    /* The functions called from the first stop to the last start. */
    std::set<std::string> while_stopped() const {
        uint64_t first = cursor, last = 0;
        for (uint64_t i = 0; i < cursor; i++) {
            if (!strcmp(names[calls[i]], "SuspendThread") && first == cursor) first = i;
            if (!strcmp(names[calls[i]], "ResumeThread")) last = i;
        }
        std::set<std::string> found;
        for (uint64_t i = first; i <= last && i < cursor; i++) found.insert(names[calls[i]]);
        return found;
    }
};

static void name_calls_while_stopped(Dll &dll) {
    static const std::set<std::string> harmless = {"SuspendThread", "ResumeThread", "GetThreadContext", "GetThreadPriority", "SetThreadPriority", "WaitForSingleObject", "NtGetNextThread",
        "GetThreadId", "GetCurrentThreadId", "CloseHandle", "VirtualQuery", "ReadProcessMemory", "FlushInstructionCache", "GetLastError", "memset"};
    Family family(dll);
    for (auto &site : sites) family.add(site, dll.address("hooks_keep_lightly"), 0);
    static ImportLog &log = *new ImportLog(dll.module); /* never freed: the DLL calls through it until the end */
    bool ok = true;
    std::string list;
    for (bool publish : {true, false}) {
        log.cursor = 0;
        ok &= family.swap(publish) == Done;
        for (auto &name : log.while_stopped()) { ok &= harmless.count(name) == 1; if (list.find(name) == std::string::npos) list += " " + name; }
    }
    check(ok && !list.empty(), "between the first stop and the last start the DLL calls only%s", list.c_str());
    family.close();
}

static int failing_flushes;
static BOOL WINAPI flush_or_fail(HANDLE process, const void *at, SIZE_T size) {
    if (at == nullptr && failing_flushes > 0) { failing_flushes--; SetLastError(31); return FALSE; }
    return FlushInstructionCache(process, at, size);
}
static void *protected_site;
static BOOL WINAPI protect_or_fail(void *at, SIZE_T size, DWORD protection, DWORD *previous) {
    if (at == protected_site) { SetLastError(ERROR_ACCESS_DENIED); return FALSE; }
    return VirtualProtect(at, size, protection, previous);
}
static BOOL WINAPI no_context(HANDLE, CONTEXT *) { SetLastError(ERROR_GEN_FAILURE); return FALSE; }
static BOOLEAN WINAPI no_functions(RUNTIME_FUNCTION *, DWORD, DWORD64) { return FALSE; }
static BOOLEAN WINAPI never_forget(RUNTIME_FUNCTION *) { return FALSE; }

/* Threads that only count, to see whether everyone runs. */
struct Runners {
    std::atomic<bool> stop{false};
    std::atomic<uint64_t> counts[4] = {};
    std::vector<std::thread> threads;
    Runners() { for (auto &count : counts) threads.emplace_back([&] { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL); while (!stop) { count++; Sleep(0); } }); }
    ~Runners() { stop = true; for (auto &thread : threads) thread.join(); }
    bool running() {
        uint64_t before[4];
        for (int i = 0; i < 4; i++) before[i] = counts[i];
        for (int wait = 0; wait < 2000; wait++) {
            bool all = true;
            for (int i = 0; i < 4; i++) all &= counts[i] > before[i];
            if (all) { bool own = true; for (auto &t : threads) own &= GetThreadPriority(t.native_handle()) == THREAD_PRIORITY_BELOW_NORMAL; return own; }
            Sleep(1);
        }
        return false;
    }
};

static void fail_in_every_step(Dll &dll) {
    Originals originals;
    Runners others;
    Family family(dll);
    for (auto &site : sites) family.add(site, dll.address("hooks_keep_lightly"), (uint64_t)&failures);
    {
        Import flush(dll, "FlushInstructionCache", flush_or_fail);
        failing_flushes = 1;
        bool ok = family.swap(true) == RolledBack && family.windows_error == 31 && originals.back();
        check(ok && others.running() && family.settle(true) == Done && family.settle(false) == Done, "a failed flush brings the old bytes back, and the next try works");
        failing_flushes = 2;
        ok = family.swap(true) == RolledBack && originals.back();
        Family second(dll);
        failing_flushes = 0;
        check(ok && family.settle(false) == Done && originals.back(), "two failed flushes leave the sites owned until a restoration is proved");
        second.add(sites[0], 0, 0);
        failing_flushes = 2;
        ok = second.swap(true) == RolledBack;
        check(ok && second.close() == 1, "a family that can't prove its bytes keeps its memory");
        failing_flushes = 0;
        Family growing(dll);
        ok = growing.add(sites[1], 0, 0) && growing.swap(true) == Done && growing.add(sites[2], 0, 0);
        failing_flushes = 1;
        ok &= growing.swap(true) == RolledBack && sites[1].at[0] == 0xe9 && !memcmp(sites[2].at, originals.bytes[2].data(), 16);
        ok &= growing.swap(true) == Done && sites[2].at[0] == 0xe9 && growing.swap(false) == Done && originals.back() && growing.close() == 0;
        check(ok, "a failed flush leaves the hooks that already stood as they were");
    }
    {
        protected_site = sites[7].at;
        Import protect(dll, "VirtualProtect", protect_or_fail);
        MEMORY_BASIC_INFORMATION page;
        bool ok = family.swap(true) == Failed && family.windows_error == ERROR_ACCESS_DENIED && originals.back();
        VirtualQuery(sites[0].at, &page, sizeof page);
        check(ok && page.Protect == PAGE_EXECUTE_READ && others.running(), "a page that can't be opened stops the whole family, and the others are closed again");
    }
    {
        Import context(dll, "GetThreadContext", no_context);
        bool ok = family.swap(true) == Failed && family.windows_error == ERROR_GEN_FAILURE && originals.back();
        check(ok && others.running(), "a thread that can't be located stops the swap, and everyone runs again at their own priority");
    }
    bool ok = family.swap(true, true) == Trapped && originals.back() && others.running();
    check(ok && family.settle(true) == Done && family.settle(false) == Done && others.running(), "a trap while everyone is stopped: everyone runs again, and the next swap works");
    DWORD previous;
    VirtualProtect(sites[1].at, 16, PAGE_EXECUTE_READWRITE, &previous);
    uint8_t own = sites[1].at[15];
    sites[1].at[15] ^= 0xff;
    ok = family.swap(true) == ForeignBytes;
    sites[1].at[15] = own;
    check(ok && originals.back() && family.settle(true) == Done && family.settle(false) == Done, "one unexpected byte at one site stops the whole family");
    check(family.close() == 0, "the family goes once every site is restored");
    {
        Import functions(dll, "RtlAddFunctionTable", no_functions);
        Family refused(dll);
        check(!refused.add(sites[9], 0, 0) && refused.why == "Windows refused the unwind data" && !refused.add(sites[5], 0, 0), "a hook without unwind data is refused");
    }
    Import forget(dll, "RtlDeleteFunctionTable", never_forget);
    Family kept(dll);
    Placed placed;
    kept.add(sites[9], dll.address("hooks_keep_lightly"), 0, &placed);
    kept.close();
    DWORD64 base;
    check(RtlLookupFunctionEntry(placed.bridge, &base, nullptr) != nullptr, "a bridge Windows won't forget stays mapped");
}

/* A thread we can put anywhere: it is stopped for good and only its context says where it is. */
struct Parked {
    std::atomic<bool> stop{false};
    std::atomic<bool> up{false};
    std::thread thread;
    CONTEXT real{};
    Parked() : thread([this] { up = true; while (!stop) YieldProcessor(); }) {
        while (!up) Sleep(0);
        SuspendThread(thread.native_handle());
        real.ContextFlags = CONTEXT_FULL;
        GetThreadContext(thread.native_handle(), &real);
    }
    void put(uint64_t rip) { CONTEXT c = real; c.Rip = rip; SetThreadContext(thread.native_handle(), &c); }
    ~Parked() { put(real.Rip); ResumeThread(thread.native_handle()); stop = true; thread.join(); }
};

static void park_everywhere(Dll &dll) {
    Parked parked;
    for (auto &site : sites) {
        Family family(dll);
        Placed placed;
        family.add(site, dll.address("hooks_keep_lightly"), (uint64_t)&failures, &placed);
        Landing landing{};
        if (site.kind != Tap) dll.landing(site.shell, &landing);
        bool counted = landing.counter || site.kind == Tap;
        size_t owned = site.checked;
        char why[64];
        if (site.kind == Tap) { int span = dll.tap_span(site.at, 16, why, sizeof why); owned = span ? span : 15; }
        std::vector<uint64_t> busy{(uint64_t)site.at, (uint64_t)site.at + owned - 1}, free{(uint64_t)site.at - 1, (uint64_t)site.at + owned};
        for (uint64_t at : {placed.page, placed.page + 13}) (counted ? busy : free).push_back(at);
        if (site.kind == Tap) for (uint64_t at : {placed.bridge, placed.bridge + 4095}) busy.push_back(at);
        if (landing.counter) for (uint64_t at : {landing.stub, landing.stub_end - 1}) busy.push_back(at);
        bool ok = true;
        for (bool publish : {true, false}) {
            for (uint64_t at : busy) { parked.put(at); ok &= family.swap(publish) == Busy; }
            for (uint64_t at : free) { parked.put(at); ok &= family.swap(publish) == Done && family.swap(!publish) == Done; }
            parked.put(parked.real.Rip);
            ok &= family.swap(publish) == Done;
        }
        check(ok && family.close() == 0, "%s: a thread in any of %zu places keeps the site as it is, one next to it doesn't", site.name, busy.size());
    }
}

static HANDLE entered, leave;
static void wait_inside() { SetEvent(entered); WaitForSingleObject(leave, INFINITE); }

/* A thread inside the game's function, below our frame. */
static void restore_around_a_call(Dll &dll) {
    entered = CreateEventA(nullptr, FALSE, FALSE, nullptr);
    leave = CreateEventA(nullptr, FALSE, FALSE, nullptr);
    for (auto &site : sites) {
        if (!site.has_body()) continue;
        bool counted = site.kind == CountedInline || site.kind == CountedCall || site.kind == IndirectCall;
        Probe probe;
        Object object{};
        prepare(probe, site, object);
        probe.raise = wait_inside;
        Family family(dll);
        bool ok = family.add(site, 0, 0) && family.swap(true) == Done;
        std::thread inside([&] { site.enter(&probe); });
        WaitForSingleObject(entered, INFINITE);
        ok &= family.swap(false) == (counted ? Busy : Done);
        SetEvent(leave);
        inside.join();
        ok &= probe.continued == 1 && probe.wrong == 0 && family.swap(false) == Done && family.close() == 0;
        check(ok, "%s: %s while a call is inside the game's function", site.name, counted ? "not restored" : "restored");
    }
}

void inject_failures(Dll &dll) {
    fail_in_every_step(dll);
    park_everywhere(dll);
    restore_around_a_call(dll);
    name_calls_while_stopped(dll);
}
