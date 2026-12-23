/* What the scenarios share. Each runs in a process of its own. */
#pragma once
#include "recorder.h"

extern std::wstring dll, folder;
/* The first bytes of every hooked place, as the game was built. */
struct Code {
    uint8_t bytes[HOOKS][16];
    Code();
    bool same(uint32_t hook) const;
    bool same() const;
};
extern const Code original;
bool is_hooked();
inline bool has(const std::string &text, const char *part) { return text.find(part) != std::string::npos; }

inline ULONGLONG microseconds() { LARGE_INTEGER t, f; QueryPerformanceCounter(&t); QueryPerformanceFrequency(&f); return (ULONGLONG)(t.QuadPart * 1000000 / f.QuadPart); }

/* The game's own thread, playing hour after hour. */
struct Player {
    std::atomic<bool> stop{false};
    std::atomic<uint64_t> hours{0}, raised{0};
    std::atomic<uint64_t> hooked{0};    /* hours whose update ran through our hook for certain */
    std::atomic<DWORD> id{0};
    std::thread thread;
    Player() : thread([this] {
        id = GetCurrentThreadId();
        /* An hour in a millisecond is still ten times faster than the real game. */
        while (!stop) { for (ULONGLONG t = microseconds(); microseconds() - t < 1000;) SwitchToThread(); bool before = is_hooked(); play_hour(); hooked += before && is_hooked(); hours++; raised += GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_HIGHEST; }
    }) {}
    ~Player() { end(); }
    void end() { stop = true; if (thread.joinable()) thread.join(); }
    bool play(uint64_t more) { uint64_t until = hours + more; return wait_until([&] { return hours >= until; }, 60000); }
    int priority() const { HANDLE t = OpenThread(THREAD_QUERY_INFORMATION, FALSE, id); int p = GetThreadPriority(t); CloseHandle(t); return p; }
};

/* The DLL has left, and its last status is right. `error`: a part of the error it must tell, or null for none. */
void check_left(const Recorder &r, const char *error, const char *batches = "proven");
void check_game();
/* An hour in which nothing happens but `work`, inside the batch. */
void quiet_hour(const std::function<void()> &work = [] {});

struct Scenario { const wchar_t *name; void (*run)(); };
extern const std::vector<Scenario> more_scenarios;
