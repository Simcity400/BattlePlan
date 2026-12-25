#pragma once
#include <windows.h>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>
#include <map>
#include <string>
#include <thread>
#include <vector>

struct Country {
    uint32_t row, unused;
    volatile int64_t stock, mirror;
    char rest[40];
};
static_assert(sizeof(Country) == 64);
struct Fort {
    uint32_t row, unused;
    volatile int64_t level, mirror;
    char rest[40];
};
static_assert(sizeof(Fort) == 64);
struct World { int32_t hour; uint32_t count; Country *countries; Fort *forts; uint32_t fort_count, wants_loads; };
static_assert(offsetof(World, forts) == 16 && offsetof(World, wants_loads) == 28);
constexpr uint32_t FORTS = 70;
constexpr uint32_t ROWS = 300, STRIKERS = 16;
constexpr uint32_t QUIET_ROW = ROWS - 1;
struct Commands { std::function<void()> run; uint64_t token; };

extern "C" {
__declspec(dllexport) extern World game_world;
__declspec(dllexport) uint64_t game_batch(Commands *commands);
__declspec(dllexport) void game_hourly(World *world, Commands *commands);
int64_t game_set_stock(Country *country, int64_t amount, uint64_t pause);
int64_t game_add_stock(Country *country, int64_t amount, uint64_t pause);
__declspec(dllexport) Country *game_grant(World *world, int64_t amount);
__declspec(dllexport) void game_levy(World *world, int64_t amount);
__declspec(dllexport) void game_rename(Country *country, const char *name, uint64_t length);
__declspec(dllexport) double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six);
__declspec(dllexport) float game_forecast(Country *country, float factor);
int64_t game_enter_build(Fort *fort, int64_t amount);
int64_t game_raze(Fort *fort, const int64_t *level);
int64_t game_enter_drill(Fort *fort, int64_t amount);
int64_t game_enter_muster(Fort *fort, int64_t amount);
int64_t game_enter_repair(Fort *fort, int64_t amount, void *const *table);
int64_t game_tribute(Country *country, int64_t amount, uint64_t pause);
int64_t game_repair_work(Fort *fort, int64_t amount);
__declspec(dllexport) uint64_t game_world_load(World *world, uint64_t save);
__declspec(dllexport) void game_world_delete(World *world);
void game_enter_reset(World *world);
__declspec(dllexport) extern char game_missing[32];
}

enum Mood { CALM, THROW, RAISE };
extern thread_local Mood stock_mood, batch_mood, hourly_mood, fort_mood;
extern thread_local const std::atomic<bool> *stock_waits_for;
extern thread_local const std::function<void()> *stock_does;
extern thread_local const std::function<void()> *fort_does;
extern thread_local uint32_t granted_row;
struct Refused { int64_t token; };
constexpr DWORD RAISED = 0xE0001234;
extern std::atomic<int64_t> cleaned, begun;

struct Hour { std::vector<int64_t> least, most, forts; std::vector<uint64_t> strikes; std::vector<std::pair<uint32_t, int64_t>> later; };
enum FortWork : uint32_t { BUILT, RAZED, DRILLED, REPAIRED, MUSTERED };
struct Work { FortWork how; uint32_t row; int64_t amount; };
struct Truth {
    std::vector<Work> works;
    std::map<int32_t, Hour> hours;
    std::atomic<uint64_t> struck[STRIKERS];
    std::atomic<uint64_t> wrong{0};
    bool ends_with_update = false;
};
extern Truth truth;

void play_hour();
void note_hour();
int64_t saved_stock(uint64_t save, uint32_t row);
int64_t saved_level(uint64_t save, uint32_t row);
void set_stock(uint32_t row, int64_t amount, uint64_t pause);
void strike(uint32_t striker, uint64_t serial);
void forecast(uint32_t row);
void grant(uint32_t row, int64_t amount);
void build(FortWork how, uint32_t row, int64_t amount);

struct Crowd {
    std::atomic<bool> stop{false};
    std::vector<std::atomic<uint64_t>> calls;
    std::vector<std::thread> threads;
    explicit Crowd(uint32_t strikers = 3, uint32_t first = 1);
    ~Crowd() { end(); }
    void end() { stop = true; for (auto &t : threads) if (t.joinable()) t.join(); }
};

template <class F> bool wait_until(F done, DWORD patience = 60000) {
    for (ULONGLONG until = GetTickCount64() + patience; !done(); Sleep(1)) if (GetTickCount64() > until) return false;
    return true;
}
void check(bool ok, const char *format, ...);
extern int failures;
