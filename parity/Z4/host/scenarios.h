#pragma once
#include "recorder.h"

extern std::wstring dll, folder;
struct Code {
    uint8_t bytes[HOOKS][16];
    Code();
    bool same(uint32_t hook) const;
    bool same() const;
};
extern const Code original;
bool is_hooked();
int witness_of(const Recorder &r, uint8_t *phase);
inline bool has(const std::string &text, const char *part) { return text.find(part) != std::string::npos; }

inline ULONGLONG microseconds() { LARGE_INTEGER t, f; QueryPerformanceCounter(&t); QueryPerformanceFrequency(&f); return (ULONGLONG)(t.QuadPart * 1000000 / f.QuadPart); }

struct Player {
    std::atomic<bool> stop{false};
    std::atomic<uint64_t> hours{0}, raised{0};
    std::atomic<uint64_t> hooked{0};
    std::atomic<DWORD> id{0};
    std::thread thread;
    Player() : thread([this] {
        id = GetCurrentThreadId();
        while (!stop) { for (ULONGLONG t = microseconds(); microseconds() - t < 1000;) SwitchToThread(); bool before = is_hooked(); play_hour(); hooked += before && is_hooked(); hours++; raised += GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_HIGHEST; }
    }) {}
    ~Player() { end(); }
    void end() { stop = true; if (thread.joinable()) thread.join(); }
    bool play(uint64_t more) { uint64_t until = hours + more; return wait_until([&] { return hours >= until; }, 60000); }
    int priority() const { HANDLE t = OpenThread(THREAD_QUERY_INFORMATION, FALSE, id); int p = GetThreadPriority(t); CloseHandle(t); return p; }
};

void check_left(const Recorder &r, const char *error, const char *batches = "proven");
void check_game();
void family_goes(const char *family, const char *cause, const std::function<void(const Recorder &)> &traps, const std::vector<uint32_t> &silent);
int stray_threads();
int open_files(const std::wstring &below);
void quiet_hour(const std::function<void()> &work = [] {});
void until_read(const Recorder &r);
template <class F> void replace_import(HMODULE module, const char *name, F with, F &was) {
    auto base = (uint8_t *)module;
    auto headers = (IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    for (auto from = (IMAGE_IMPORT_DESCRIPTOR *)(base + headers->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress); from->Name; from++) {
        auto names = (IMAGE_THUNK_DATA *)(base + from->OriginalFirstThunk), slots = (IMAGE_THUNK_DATA *)(base + from->FirstThunk);
        for (; names->u1.AddressOfData; names++, slots++) {
            if (names->u1.Ordinal & IMAGE_ORDINAL_FLAG || strcmp(((IMAGE_IMPORT_BY_NAME *)(base + names->u1.AddressOfData))->Name, name)) continue;
            DWORD old;
            VirtualProtect(slots, sizeof *slots, PAGE_READWRITE, &old);
            was = (F)slots->u1.Function;
            slots->u1.Function = (ULONGLONG)with;
            VirtualProtect(slots, sizeof *slots, old, &old);
            return;
        }
    }
    check(false, "the DLL imports %s", name);
}

struct Seen { uint64_t general[16], flags, spare, vectors[16][2]; };
struct Scenario { const wchar_t *name; void (*run)(); };
extern const std::vector<Scenario> more_scenarios, still_scenarios, telling_scenarios, written_scenarios, noting_scenarios, busy_scenarios, tapped_scenarios;
void hold_the_attach(Recorder &r, const std::function<void()> &meanwhile, Recorder::Lies lies = {});
int32_t hold_an_hour_up(Recorder &r);
int burn(DWORD parent, DWORD times);
void left();
void bare();

struct Caught { int refused = 0, raised = 0, lost = 0; };
template <class F> static void catch_refused(Caught &caught, F &call) { try { call(); } catch (const Refused &) { caught.refused++; } }
template <class F> static __declspec(noinline) void catch_any(Caught &caught, F &call) {
    __try { catch_refused(caught, call); }
    __except (GetExceptionCode() == RAISED ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) { caught.raised++; }
}
struct Held { uint64_t given[28], found[28]; };
extern "C" void game_holds(void (*call)(void *), void *of, Held *held);
template <class F> static void catching(Caught &caught, F call) {
    static const char *const names[] = {"rbx", "rbp", "rsi", "rdi", "r12", "r13", "r14", "r15"};
    struct Of { Caught &caught; F &call; } of{caught, call};
    alignas(16) Held held{};
    for (uint64_t i = 0; i < 28; i++) held.given[i] = 0x4009'0000'0000'0000 + i * 0x0101'0101'0101;
    game_holds([](void *at) { Of &of = *(Of *)at; catch_any(of.caught, of.call); }, &of, &held);
    for (int i = 0; i < 28; i++) if (held.given[i] != held.found[i]) {
        caught.lost++;
        if (i < 8) printf("INFO %s held %llx, holds %llx\n", names[i], held.given[i], held.found[i]);
        else printf("INFO xmm%d.%d held %llx, holds %llx\n", 6 + (i - 8) / 2, i & 1, held.given[i], held.found[i]);
    }
}
