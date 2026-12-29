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
struct Seal { uint64_t unused; uint32_t level; uint16_t rank; uint8_t grade; };
struct World { int32_t hour; uint32_t count; Country *countries; Fort *forts; uint32_t fort_count, wants_loads, campaign, unused; int64_t load_signal; uint8_t *bulk; uint64_t bulk_lines; uint8_t state[0x2000 - 64]; };
static_assert(offsetof(World, forts) == 16 && offsetof(World, wants_loads) == 28 && offsetof(World, campaign) == 32 && offsetof(World, load_signal) == 40 && offsetof(World, bulk) == 48);
constexpr uint32_t FORTS = 70, FIRST_FORT = 1000;
constexpr uint32_t ROWS = 300, STRIKERS = 16;
constexpr uint32_t QUIET_ROW = ROWS - 1, OWN_ROW = ROWS - 2;
struct Commands { std::function<void()> run; uint64_t token; };

extern "C" {
__declspec(dllexport) extern World game_world;
__declspec(dllexport) extern uint8_t *game_image;
__declspec(dllexport) extern uint32_t game_own_place[2];
__declspec(dllexport) uint64_t game_batch(Commands *commands);
__declspec(dllexport) void game_hourly(World *world, Commands *commands);
int64_t game_set_stock(Country *country, int64_t amount, uint64_t pause);
int64_t game_add_stock(Country *country, int64_t amount, uint64_t pause);
__declspec(dllexport) Country *game_grant(World *world, int64_t amount);
__declspec(dllexport) void game_levy(World *world, int64_t amount);
__declspec(dllexport) int64_t game_enlist(Country *country, int64_t amount, uint64_t pause);
__declspec(dllexport) uint64_t game_decree(uint32_t striker, uint64_t number, int32_t shift, Seal *const *seal);
uint64_t game_enter_proclaim(Country *country, int64_t amount);
__declspec(dllexport) int64_t game_muster(Country *country, int64_t amount);
void game_enter_muster(Country *countries, uint32_t count, int64_t amount);
__declspec(dllexport) uint64_t game_settle(Country *country, int64_t amount, uint64_t three, uint64_t four, uint64_t five, uint64_t six);
__declspec(dllexport) void game_rename(Country *country, const char *name, uint64_t length);
__declspec(dllexport) double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six);
struct Roll { const uint64_t *names; uint32_t room, count; };
__declspec(dllexport) uint64_t game_enroll(Roll *roll, uint64_t more);
__declspec(dllexport) uint64_t game_quote(uint64_t what);
__declspec(dllexport) float game_forecast(Country *country, float factor);
int64_t game_enter_build(Fort *fort, int64_t amount);
int64_t game_raze(Fort *fort, const int64_t *level);
int64_t game_enter_drill(Fort *fort, int64_t amount);
int64_t game_enter_widen(Fort *fort, int64_t amount);
int64_t game_enter_repair(Fort *fort, int64_t amount, void *const *table);
int64_t game_tribute(Country *country, int64_t amount, uint64_t pause);
int64_t game_repair_work(Fort *fort, int64_t amount);
__declspec(dllexport) uint64_t game_world_load(World *world, uint64_t save);
__declspec(dllexport) void game_world_delete(World *world);
void game_enter_reset(World *world);
__declspec(dllexport) extern char game_missing[32];
}

void lay_world();
/* The lists of DLC and mods that the game was started with: one DLC and one mod, mounted over the game. Without `is_there` the game has none that anybody can read. */
void lay_content(bool is_there);
void lay_clock();
void lay_first(uint32_t place, int64_t value);
void lay_second(uint32_t place, int64_t value);

enum Mood { CALM, THROW, RAISE };
extern thread_local Mood stock_mood, batch_mood, hourly_mood, fort_mood;
extern thread_local const std::atomic<bool> *stock_waits_for;
extern thread_local const std::function<void()> *stock_does, *forecast_does;
extern thread_local const std::function<void()> *fort_does;
extern thread_local uint32_t granted_row;
struct Refused { int64_t token; };
constexpr DWORD RAISED = 0xE0001234;
extern std::atomic<int64_t> cleaned, begun;

struct Level { uint32_t row; int64_t level; bool is_late; };
struct Hour { std::vector<int64_t> least, most, newest, forts; std::vector<uint64_t> strikes, decrees, last_strikes, last_decrees; std::vector<Level> later; };
enum FortWork : uint32_t { BUILT, RAZED, DRILLED, REPAIRED, WIDENED };
struct Work { FortWork how; uint32_t row; int64_t amount; };
constexpr uint64_t ENDS = 4;
struct Truth {
    std::vector<Work> works;
    std::map<int32_t, Hour> hours;
    std::atomic<uint64_t> struck[STRIKERS], decreed[STRIKERS];
    std::atomic<uint64_t> over{0};
    std::atomic<bool> goes_on{false};
    std::atomic<int64_t> late_stock[ENDS][ROWS];
    std::atomic<uint64_t> begun_strikes[STRIKERS], begun_decrees[STRIKERS], late_strikes[ENDS][STRIKERS], late_decrees[ENDS][STRIKERS];
    std::atomic<uint64_t> wrong{0};
    bool ends_with_update = false;
};
extern Truth truth;
extern thread_local Country own_country;

uint64_t play_batch(Commands *commands);
void play_hour();
void note_hour();
int64_t saved_stock(uint64_t save, uint32_t row);
int64_t saved_level(uint64_t save, uint32_t row);
void set_stock(uint32_t row, int64_t amount, uint64_t pause);
void strike(uint32_t striker, uint64_t serial);
void forecast(uint32_t row);
void enlist(uint32_t row, int64_t amount);
void decree(uint32_t striker);
void proclaim(uint32_t row, int64_t amount);
void muster(int64_t amount);
void settle(uint32_t row, int64_t amount);
constexpr uintptr_t NOWHERE = 0x10;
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
