/* What Windows answers to each question of the collector, one line for each: `ASK name: answer`. Played on Windows, Wine and Proton,
   the lines that differ are the ones that need another way (`run.py probe`). It asks nothing about who answers. */
#include <windows.h>
#include <intrin.h>
#include <tlhelp32.h>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>
#include <string>
#include <thread>
#include <vector>

using NextThread = LONG(NTAPI *)(HANDLE, HANDLE, ACCESS_MASK, ULONG, ULONG, HANDLE *);
using AskThread = LONG(NTAPI *)(HANDLE, int, void *, ULONG, ULONG *);
using AskSystem = LONG(NTAPI *)(int, void *, ULONG, ULONG *);
template <class F> static F ntdll(const char *name) { return (F)(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), name); }

static uint64_t now_ns() {
    LARGE_INTEGER t, f;
    QueryPerformanceCounter(&t);
    QueryPerformanceFrequency(&f);
    return (uint64_t)((double)t.QuadPart * 1e9 / (double)f.QuadPart);
}
struct Spinner {
    std::atomic<bool> stop{false}, up{false};
    std::thread thread{[this] { up = true; while (!stop) YieldProcessor(); }};
    Spinner() { while (!up) SwitchToThread(); Sleep(5); }
    ~Spinner() { stop = true; thread.join(); }
};
struct Sleeper {
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::atomic<bool> up{false};
    std::thread thread{[this] { up = true; WaitForSingleObject(never, INFINITE); }};
    Sleeper() { while (!up) SwitchToThread(); Sleep(20); }
    ~Sleeper() { SetEvent(never); thread.join(); CloseHandle(never); }
};

static std::vector<SYSTEM_CPU_SET_INFORMATION> cpu_sets() {
    alignas(8) static uint8_t bytes[65536];
    ULONG length = 0;
    std::vector<SYSTEM_CPU_SET_INFORMATION> sets;
    SetLastError(0);
    BOOL yes = GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, nullptr, 0);
    printf("ASK GetSystemCpuSetInformation: %d, error %lu, %lu bytes\n", yes, yes ? 0 : GetLastError(), length);
    for (ULONG at = 0; yes && at + sizeof(SYSTEM_CPU_SET_INFORMATION) <= length;) {
        auto set = (SYSTEM_CPU_SET_INFORMATION *)(bytes + at);
        if (!set->Size) break;
        sets.push_back(*set);
        at += set->Size;
    }
    std::vector<int> cores(256);
    int different = 0;
    for (auto &s : sets) different += !cores[s.CpuSet.CoreIndex]++;
    if (!sets.empty()) printf("ASK cpu sets: %zu of %lu bytes each, first id %lu, last processor %u, %d cores\n", sets.size(), sets[0].Size, sets[0].CpuSet.Id, sets.back().CpuSet.LogicalProcessorIndex, different);
    return sets;
}
static size_t processors_used(const std::function<void()> &before) {
    size_t used = 0;
    std::thread([&] {
        std::vector<int> seen(256);
        before();
        for (uint64_t until = now_ns() + 300000000; now_ns() < until; Sleep(0)) used += !seen[GetCurrentProcessorNumber()]++;
    }).join();
    return used;
}
static void processors() {
    auto sets = cpu_sets();
    DWORD_PTR ours = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &ours, &all);
    printf("ASK processors: %u groups, %lu active, affinity %llx\n", GetActiveProcessorGroupCount(), GetActiveProcessorCount(ALL_PROCESSOR_GROUPS), (unsigned long long)ours);
    if (sets.size() < 2) return;
    ULONG one = sets[1].CpuSet.Id;
    SetLastError(0);
    BOOL set = SetThreadSelectedCpuSets(GetCurrentThread(), &one, 1);
    DWORD why = set ? 0 : GetLastError();
    printf("ASK SetThreadSelectedCpuSets: %d, error %lu\n", set, why);
    BOOL none = SetThreadSelectedCpuSets(GetCurrentThread(), nullptr, 0);
    printf("ASK SetThreadSelectedCpuSets, back to all: %d\n", none);
    int broke_out = 0;
    std::thread([&] {
        for (size_t left_out = 0; left_out < sets.size(); left_out++) {
            std::vector<ULONG> others;
            for (size_t i = 0; i < sets.size(); i++) if (i != left_out) others.push_back(sets[i].CpuSet.Id);
            SetThreadSelectedCpuSets(GetCurrentThread(), others.data(), (ULONG)others.size());
            bool there = false;
            for (uint64_t until = now_ns() + 30000000; now_ns() < until; Sleep(0)) there |= GetCurrentProcessorNumber() == sets[left_out].CpuSet.LogicalProcessorIndex;
            broke_out += there;
        }
    }).join();
    printf("ASK a thread kept off one processor by cpu sets: %s\n", broke_out ? "goes there all the same" : "stays away");
    printf("INFO in %d of %zu cases it did\n", broke_out, sets.size());
    size_t with_sets = processors_used([&] { SetThreadSelectedCpuSets(GetCurrentThread(), &one, 1); });
    size_t with_mask = processors_used([&] { SetThreadAffinityMask(GetCurrentThread(), 2); });
    printf("ASK a thread kept on one processor: %s by a cpu set, %s by an affinity mask\n", with_sets == 1 ? "stays" : "wanders", with_mask == 1 ? "stays" : "wanders");
}

/* Whether a flush reaches a processor that is running one of our threads: that thread sees a gap in its clock. */
static std::atomic<uint64_t> gap_from[4096], gap_to[4096], gaps;
static void flush_buffers() {
    std::atomic<bool> stop{false}, up{false};
    std::thread other([&] {
        for (uint64_t last = __rdtsc(); !stop; up = true) {
            uint64_t at = __rdtsc();
            if (at - last > 700 && gaps < 4096) { gap_from[gaps] = last; gap_to[gaps] = at; gaps++; }
            last = at;
        }
    });
    while (!up) SwitchToThread();
    Sleep(20);
    int met = 0, times = 200;
    uint64_t spent = 0;
    for (int i = 0; i < times; i++) {
        uint64_t first = gaps, from = __rdtsc();
        FlushProcessWriteBuffers();
        uint64_t to = __rdtsc();
        spent += to - from;
        for (uint64_t until = __rdtsc() + 20000; __rdtsc() < until;) YieldProcessor();
        bool seen = false;
        for (uint64_t g = first; g < gaps; g++) seen |= gap_from[g] < to && gap_to[g] > from;
        met += seen;
    }
    stop = true;
    other.join();
    printf("ASK FlushProcessWriteBuffers: a running thread noticed %d of %d, %llu ticks each\n", met, times, (unsigned long long)(spent / (uint64_t)times));

    /* The gate's own order: he writes that he is inside and reads the gate, we shut the gate, flush, and look whether he is inside. */
    static std::vector<uint64_t> far_away(1 << 25);
    alignas(64) static volatile uint32_t inside, gate;
    alignas(64) static std::atomic<uint32_t> round, answered;
    static volatile uint32_t he_saw;
    constexpr uint32_t ROUNDS = 400000;
    std::thread writer([&] {
        uint64_t seed = 1;
        for (uint32_t r = 1; r <= ROUNDS; r++) {
            while (round.load(std::memory_order_acquire) != r) {}
            /* What a game does before: it writes to memory that no cache holds, and what comes after waits behind that. */
            for (uint32_t i = 0; i < 24; i++) { seed = seed * 6364136223846793005u + 1442695040888963407u; ((volatile uint64_t *)far_away.data())[seed >> 39] = r; }
            inside = 1;
            _ReadWriteBarrier();
            he_saw = gate;
            answered.store(r, std::memory_order_release);
        }
    });
    uint32_t both = 0;
    for (uint32_t r = 1; r <= ROUNDS; r++) {
        inside = 0;
        gate = 0;
        _mm_mfence();
        round.store(r, std::memory_order_release);
        for (uint64_t until = __rdtsc() + r % 64 * 32; __rdtsc() < until;) {}
        _InterlockedExchange((volatile long *)&gate, 1);
        FlushProcessWriteBuffers();
        uint32_t we_saw = inside;
        while (answered.load(std::memory_order_acquire) != r) {}
        both += !we_saw && !he_saw;
    }
    writer.join();
    printf("ASK the gate's order with that flush: broken %s\n", both ? "sometimes" : "never");
    printf("INFO broken %u times of %u\n", both, ROUNDS);
}

static void waiting() {
    volatile LONG word = 0;
    LONG same = 0, other = 1;
    uint64_t from = now_ns();
    BOOL answer = WaitOnAddress(&word, &same, 4, 5);
    DWORD why = GetLastError();
    uint64_t took = now_ns() - from;
    BOOL at_once = WaitOnAddress(&word, &other, 4, 1000);
    printf("ASK WaitOnAddress: after its time %d, error %lu, %s; with another value %d\n", answer, why, took < 4000000 ? "too early" : took > 40000000 ? "late" : "in time", at_once);
    std::atomic<int> turns{0};
    std::thread partner([&] { for (int i = 0; i < 20000; i++) { LONG zero = 0; while (word == 0) WaitOnAddress(&word, &zero, 4, INFINITE); word = 0; WakeByAddressSingle((void *)&word); turns++; } });
    from = now_ns();
    for (int i = 0; i < 20000; i++) { word = 1; WakeByAddressSingle((void *)&word); LONG one = 1; while (word == 1) WaitOnAddress(&word, &one, 4, INFINITE); }
    took = now_ns() - from;
    partner.join();
    printf("ASK WaitOnAddress, there and back 20000 times: %d\n", turns.load());
    printf("INFO there and back takes %.1f us\n", (double)took / 20000 / 1e3);
    uint64_t begun = now_ns();
    for (int i = 0; i < 50; i++) Sleep(1);
    printf("INFO Sleep(1) takes %.2f ms\n", (double)(now_ns() - begun) / 50 / 1e6);
    DWORD adjustment, tick = 0;
    BOOL disabled, told = GetSystemTimeAdjustment(&adjustment, &tick, &disabled);
    printf("ASK GetSystemTimeAdjustment: %d, a tick of %lu\n", told, tick);
}

struct Scheduled { int64_t times[3]; uint64_t waited, start, process, id; int32_t priority, base; uint32_t switches, state, reason, spare; };
static_assert(sizeof(Scheduled) == 80);
static void thread_state(const char *who, HANDLE thread) {
    static const auto ask = ntdll<AskThread>("NtQueryInformationThread");
    Scheduled s{};
    ULONG written = 0;
    LONG status = ask(thread, 40, &s, sizeof s, &written);
    printf("ASK thread state, class 40, %s: %08lx, %lu bytes, id %s, state %u, reason %u, %s\n", who, (unsigned long)status, written, s.id == GetThreadId(thread) ? "right" : "wrong", s.state, s.reason, s.switches ? "switches told" : "no switches");
    ULONG64 first = 0, second = 0;
    SetLastError(0);
    BOOL told = QueryThreadCycleTime(thread, &first);
    DWORD why = told ? 0 : GetLastError();
    Sleep(30);
    QueryThreadCycleTime(thread, &second);
    FILETIME c, e, k, u;
    BOOL times = GetThreadTimes(thread, &c, &e, &k, &u);
    printf("ASK QueryThreadCycleTime, %s: %d, error %lu, %s; GetThreadTimes %d\n", who, told, why, second > first ? "runs on" : first ? "stands" : "nothing", times);
}
static void threads() {
    { Sleeper s; thread_state("one that sleeps", s.thread.native_handle()); }
    { Spinner s; thread_state("one that runs", s.thread.native_handle()); }
    ULONG64 cycles = 0;
    SetLastError(0);
    BOOL told = QueryProcessCycleTime(GetCurrentProcess(), &cycles);
    printf("ASK QueryProcessCycleTime: %d, error %lu, %s\n", told, told ? 0 : GetLastError(), cycles ? "a number" : "nothing");
    static const auto next = ntdll<NextThread>("NtGetNextThread");
    printf("ASK NtGetNextThread: %s\n", next ? "there" : "missing");
    if (next) {
        Sleeper a, b;
        HANDLE at = nullptr, then;
        LONG status;
        int count = 0;
        for (; (status = next(GetCurrentProcess(), at, THREAD_ALL_ACCESS, 0, 0, &then)) >= 0; at = then) { if (at) CloseHandle(at); count++; }
        printf("ASK NtGetNextThread, own and two more: %s, ends with %08lx\n", count >= 3 ? "all" : "too few", (unsigned long)status);
    }
    HANDLE own = GetCurrentThread();
    BOOL set = SetThreadPriority(own, THREAD_PRIORITY_TIME_CRITICAL);
    int read = GetThreadPriority(own);
    SetThreadPriority(own, THREAD_PRIORITY_NORMAL);
    printf("ASK SetThreadPriority: %d, reads back %d\n", set, read);
    /* Two threads, one processor: who gets it? */
    std::atomic<bool> stop{false}, go{false};
    std::atomic<uint64_t> high{0}, low{0};
    auto run = [&](int priority, std::atomic<uint64_t> &turns) {
        SetThreadAffinityMask(GetCurrentThread(), 2);
        SetThreadPriority(GetCurrentThread(), priority);
        while (!go) Sleep(1);
        while (!stop) turns.fetch_add(1, std::memory_order_relaxed);
    };
    std::thread first([&] { run(THREAD_PRIORITY_HIGHEST, high); }), second([&] { run(THREAD_PRIORITY_NORMAL, low); });
    Sleep(50);
    go = true;
    Sleep(500);
    stop = true;
    first.join();
    second.join();
    printf("ASK a raised thread beside another on one processor: %s\n", high > 4 * low ? "goes first" : "shares it");
    printf("INFO it had %.0f%% of it\n", 100. * (double)high / (double)(high + low + 1));
}

static __declspec(noinline) uint64_t deep(int depth, HANDLE never, std::atomic<bool> &up) {
    if (depth) { volatile uint64_t keep = deep(depth - 1, never, up); return keep + 1; }
    up = true;
    WaitForSingleObject(never, INFINITE);
    return 0;
}
static __declspec(noinline) uint64_t deep_busy(int depth, const std::atomic<bool> &stop, std::atomic<bool> &up) {
    if (depth) { volatile uint64_t keep = deep_busy(depth - 1, stop, up); return keep + 1; }
    up = true;
    while (!stop) YieldProcessor();
    return 0;
}
static void unwind(const char *who, HANDLE thread, const void *through) {
    CONTEXT at{};
    MEMORY_BASIC_INFORMATION stack{};
    at.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
    if (SuspendThread(thread) == (DWORD)-1 || !GetThreadContext(thread, &at)) { printf("ASK a copied stack, %s: can't be stopped, %lu\n", who, GetLastError()); return; }
    VirtualQuery((void *)at.Rsp, &stack, sizeof stack);
    uint64_t from = at.Rsp, to = (uint64_t)stack.BaseAddress + stack.RegionSize;
    std::vector<uint64_t> copy((to - from) / 8);
    SIZE_T read = 0;
    BOOL copied = ReadProcessMemory(GetCurrentProcess(), (void *)from, copy.data(), copy.size() * 8, &read);
    ResumeThread(thread);
    uint64_t away = (uint64_t)copy.data() - from;
    int frames = 0, met = 0;
    auto into_copy = [&] { for (DWORD64 *r = &at.Rax; r <= &at.R15; r++) if (*r >= from && *r < to) *r += away; };
    into_copy();
    while (at.Rip && at.Rsp >= from + away && at.Rsp + 8 <= to + away && frames < 200) {
        DWORD64 base, frame;
        void *data;
        met += at.Rip >= (uint64_t)through && at.Rip < (uint64_t)through + 120;
        auto entry = RtlLookupFunctionEntry(at.Rip, &base, nullptr);
        if (entry) RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, at.Rip, entry, &at, &data, &frame, nullptr);
        else if (frames || !RtlPcToFileHeader((void *)at.Rip, &data)) break;
        else { at.Rip = *(uint64_t *)at.Rsp; at.Rsp += 8; }
        into_copy();
        frames++;
    }
    printf("ASK a copied stack, %s: copied %d, %s, %s\n", who, copied, met >= 6 ? "each of its frames is seen" : "frames are missing", at.Rip ? "it ends somewhere" : "it ends at the thread's start");
    printf("INFO %d frames, %d of ours, Rip %llx\n", frames, met, (unsigned long long)at.Rip);
}
static void stacks() {
    HANDLE never = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::atomic<bool> up{false}, busy_up{false}, stop{false};
    std::thread sleeps([&] { deep(6, never, up); }), runs([&] { deep_busy(6, stop, busy_up); });
    while (!up || !busy_up) Sleep(1);
    Sleep(20);
    unwind("of one that sleeps", sleeps.native_handle(), (void *)deep);
    unwind("of one that runs", runs.native_handle(), (void *)deep_busy);
    stop = true;
    SetEvent(never);
    sleeps.join();
    runs.join();
    std::vector<std::thread> many;
    ResetEvent(never);
    for (int i = 0; i < 100; i++) many.emplace_back([&] { WaitForSingleObject(never, INFINITE); });
    Sleep(100);
    uint64_t from = now_ns();
    int right = 0;
    for (auto &t : many) SuspendThread(t.native_handle());
    for (auto &t : many) { CONTEXT c{}; c.ContextFlags = CONTEXT_CONTROL; right += GetThreadContext(t.native_handle(), &c) && c.Rip; }
    for (auto &t : many) ResumeThread(t.native_handle());
    uint64_t took = now_ns() - from;
    printf("ASK a hundred threads stopped, asked and started: %d\n", right);
    printf("INFO that took %.2f ms\n", (double)took / 1e6);
    SetEvent(never);
    for (auto &t : many) t.join();
    CloseHandle(never);
}

static void process_list() {
    static const auto ask = ntdll<AskSystem>("NtQuerySystemInformation");
    std::vector<uint8_t> bytes(1 << 22);
    ULONG length = 0;
    LONG status = ask(5, bytes.data(), (ULONG)bytes.size(), &length);
    int count = 0, odd = 0;
    for (size_t at = 0; status >= 0;) {
        count++;
        odd += at % 8 != 0;
        uint32_t next = *(uint32_t *)&bytes[at];
        if (!next) break;
        at += next;
    }
    printf("ASK the list of processes: %08lx, %s\n", (unsigned long)status, odd ? "entries at odd addresses" : "each entry at a multiple of eight");
    printf("INFO %d processes, %d at odd addresses\n", count, odd);
}

extern "C" void survive(void (*call)(), const uint64_t *given, uint64_t *found);
__asm__(R"(
    .globl survive
    .def survive; .scl 2; .type 32; .endef
    .seh_proc survive
survive:
    pushq %rbx
    .seh_pushreg %rbx
    pushq %rsi
    .seh_pushreg %rsi
    pushq %rdi
    .seh_pushreg %rdi
    subq $192, %rsp
    .seh_stackalloc 192
    movups %xmm6, 32(%rsp)
    movups %xmm7, 48(%rsp)
    movups %xmm8, 64(%rsp)
    movups %xmm9, 80(%rsp)
    movups %xmm10, 96(%rsp)
    movups %xmm11, 112(%rsp)
    movups %xmm12, 128(%rsp)
    movups %xmm13, 144(%rsp)
    movups %xmm14, 160(%rsp)
    movups %xmm15, 176(%rsp)
    .seh_endprologue
    movq %rcx, %rbx
    movq %r8, %rdi
    movups (%rdx), %xmm6
    movups 16(%rdx), %xmm7
    movups 32(%rdx), %xmm8
    movups 48(%rdx), %xmm9
    movups 64(%rdx), %xmm10
    movups 80(%rdx), %xmm11
    movups 96(%rdx), %xmm12
    movups 112(%rdx), %xmm13
    movups 128(%rdx), %xmm14
    movups 144(%rdx), %xmm15
    xorps %xmm0, %xmm0
    xorps %xmm1, %xmm1
    xorps %xmm2, %xmm2
    xorps %xmm3, %xmm3
    xorps %xmm4, %xmm4
    xorps %xmm5, %xmm5
    callq *%rbx
    movups %xmm6, (%rdi)
    movups %xmm7, 16(%rdi)
    movups %xmm8, 32(%rdi)
    movups %xmm9, 48(%rdi)
    movups %xmm10, 64(%rdi)
    movups %xmm11, 80(%rdi)
    movups %xmm12, 96(%rdi)
    movups %xmm13, 112(%rdi)
    movups %xmm14, 128(%rdi)
    movups %xmm15, 144(%rdi)
    movups 32(%rsp), %xmm6
    movups 48(%rsp), %xmm7
    movups 64(%rsp), %xmm8
    movups 80(%rsp), %xmm9
    movups 96(%rsp), %xmm10
    movups 112(%rsp), %xmm11
    movups 128(%rsp), %xmm12
    movups 144(%rsp), %xmm13
    movups 160(%rsp), %xmm14
    movups 176(%rsp), %xmm15
    addq $192, %rsp
    popq %rdi
    popq %rsi
    popq %rbx
    retq
    .seh_endproc
)");
static void registers() {
    static const struct { const char *name; void (*call)(); } calls[] = {
        {"SwitchToThread", [] { SwitchToThread(); }},
        {"SetThreadPriority", [] { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL); }},
        {"WaitOnAddress", [] { static LONG word; LONG same = 0; WaitOnAddress(&word, &same, 4, 1); }},
        {"WakeByAddressAll", [] { static LONG word; WakeByAddressAll(&word); }},
        {"SetEvent", [] { static HANDLE event = CreateEventW(nullptr, TRUE, FALSE, nullptr); SetEvent(event); }},
        {"FlushProcessWriteBuffers", [] { FlushProcessWriteBuffers(); }},
        {"Sleep(0)", [] { Sleep(0); }},
    };
    uint64_t full[20], zero[20] = {0}, found[20];
    for (int i = 0; i < 20; i++) full[i] = 0x0123456789abcdefull * (uint64_t)(i + 1);
    for (auto &c : calls) {
        int lost_full = 0, lost_zero = 0;
        for (int i = 0; i < 2000; i++) {
            survive(c.call, full, found);
            lost_full += memcmp(full, found, sizeof full) != 0;
            survive(c.call, zero, found);
            lost_zero += memcmp(zero, found, sizeof zero) != 0;
        }
        printf("ASK xmm6 to xmm15 over %s: %s, and zeros %s\n", c.name, lost_full ? "changed" : "kept", lost_zero ? "changed" : "kept");
    }
}

static void files() {
    wchar_t folder[MAX_PATH], from[MAX_PATH], to[MAX_PATH];
    GetTempPathW(MAX_PATH, folder);
    swprintf(from, MAX_PATH, L"%lslx1-from.tmp", folder);
    swprintf(to, MAX_PATH, L"%lslx1-to.tmp", folder);
    auto make = [](const wchar_t *path) { CloseHandle(CreateFileW(path, GENERIC_WRITE, 7, nullptr, CREATE_ALWAYS, 0, nullptr)); };
    make(from);
    make(to);
    HANDLE reader = CreateFileW(to, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, 0, nullptr);
    HANDLE file = CreateFileW(from, DELETE, 7, nullptr, OPEN_EXISTING, 0, nullptr);
    alignas(8) static uint8_t room[4096];
    auto info = (FILE_RENAME_INFO *)room;
    info->Flags = FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS;
    info->FileNameLength = (DWORD)(wcslen(to) * 2);
    memcpy(info->FileName, to, info->FileNameLength + 2);
    SetLastError(0);
    BOOL renamed = SetFileInformationByHandle(file, FileRenameInfoEx, info, (DWORD)(offsetof(FILE_RENAME_INFO, FileName) + info->FileNameLength + 2));
    printf("ASK a file moved over one that is open: %d, error %lu\n", renamed, renamed ? 0 : GetLastError());
    CloseHandle(file);
    CloseHandle(reader);
    make(from);
    reader = CreateFileW(to, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, 0, nullptr);
    SetLastError(0);
    renamed = MoveFileExW(from, to, MOVEFILE_REPLACE_EXISTING);
    printf("ASK one moved over one that nobody may delete: %d, error %lu\n", renamed, renamed ? 0 : GetLastError());
    CloseHandle(reader);
    HANDLE lock = CreateFileW(to, GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr), second = CreateFileW(to, GENERIC_READ, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    printf("ASK a file opened twice for one alone: %s, error %lu\n", second == INVALID_HANDLE_VALUE ? "refused" : "given", second == INVALID_HANDLE_VALUE ? GetLastError() : 0);
    CloseHandle(lock);
    DeleteFileW(from);
    DeleteFileW(to);
}
static void pages() {
    static const uint8_t nothing[] = {0xc3};
    (void)nothing;
    MEMORY_BASIC_INFORMATION m{};
    DWORD before = 0, was = 0;
    void *at = (void *)(uint64_t)&process_list;
    VirtualQuery(at, &m, sizeof m);
    BOOL open = VirtualProtect(at, 16, PAGE_EXECUTE_READWRITE, &before);
    MEMORY_BASIC_INFORMATION opened{}, closed{};
    VirtualQuery(at, &opened, sizeof opened);
    *(volatile uint8_t *)at = *(volatile uint8_t *)at;
    BOOL close = VirtualProtect(at, 16, before, &was);
    VirtualQuery(at, &closed, sizeof closed);
    printf("ASK a page of the program's code: %lx, opened %d as %lx, was %lx, written %lx, closed %d as %lx\n", m.Protect, open, opened.Protect, before, was, close, closed.Protect);
    DWORD flags = 0;
    BOOL told = GetProcessMitigationPolicy(GetCurrentProcess(), (PROCESS_MITIGATION_POLICY)15, &flags, sizeof flags);
    printf("ASK shadow stacks: %d, flags %lx\n", told, flags);
    printf("ASK FlushInstructionCache: %d\n", FlushInstructionCache(GetCurrentProcess(), nullptr, 0));
}

/* Calling a function that Wine only names ends the program, so this question has a process of its own. */
static int read_sets_back() {
    ULONG held[64] = {0}, count = 0;
    BOOL get = GetThreadSelectedCpuSets(GetCurrentThread(), held, 64, &count);
    printf("ASK GetThreadSelectedCpuSets: %d, %lu sets\n", get, count);
    return 0;
}

int main(int argc, char **) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    if (argc > 1) return read_sets_back();
    processors();
    flush_buffers();
    waiting();
    threads();
    stacks();
    process_list();
    registers();
    files();
    pages();
    printf("END of the questions\n");
}
