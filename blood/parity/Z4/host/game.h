/* The "game": a world whose countries change on many threads, functions that throw, and the truth about it
 * all, against which the recording is checked. */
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
    /* The game always changes both in one call. In between they don't match. */
    volatile int64_t stock, mirror;
    char rest[40];
};
static_assert(sizeof(Country) == 64);
struct Fort {
    uint32_t row, unused;
    /* As in a country. Only the game's own thread builds, always within a batch, so every hour has its exact levels. */
    volatile int64_t level, mirror;
    char rest[40];
};
static_assert(sizeof(Fort) == 64);
struct World { int32_t hour; uint32_t count; Country *countries; Fort *forts; uint32_t fort_count, wants_loads; };
static_assert(offsetof(World, forts) == 16 && offsetof(World, wants_loads) == 28);
constexpr uint32_t FORTS = 70;
constexpr uint32_t ROWS = 300, STRIKERS = 16;
/* Nobody but a test writes this row, so an old value there would stay old. */
constexpr uint32_t QUIET_ROW = ROWS - 1;
struct Commands { std::function<void()> run; uint64_t token; };

extern "C" {
__declspec(dllexport) extern World game_world;
__declspec(dllexport) uint64_t game_batch(Commands *commands);
__declspec(dllexport) void game_hourly(World *world, Commands *commands);
/* Adds to a stock, always upwards. Answers the new stock. Its code lies in several pieces (game.S), and
 * `game_add_stock` does the work. */
int64_t game_set_stock(Country *country, int64_t amount, uint64_t pause);
int64_t game_add_stock(Country *country, int64_t amount, uint64_t pause);
/* Adds to the stock of a country that the game chooses itself (`granted_row`). Answers which. */
__declspec(dllexport) Country *game_grant(World *world, int64_t amount);
/* Adds to the stock of every hundredth country. Nothing in the call says which. */
__declspec(dllexport) void game_levy(World *world, int64_t amount);
__declspec(dllexport) void game_rename(Country *country, const char *name, uint64_t length);
__declspec(dllexport) double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six);
__declspec(dllexport) float game_forecast(Country *country, float factor);
/* kinds.S: functions with a hook in their middle, over a call, over a call through a table, behind a prologue with unwind
 * data, and one that ends in a jump. The last argument of `repair` is the table. */
int64_t game_enter_build(Fort *fort, int64_t amount);
int64_t game_raze(Fort *fort, const int64_t *level);
int64_t game_enter_drill(Fort *fort, int64_t amount);
int64_t game_enter_repair(Fort *fort, int64_t amount, void *const *table);
int64_t game_tribute(Country *country, int64_t amount, uint64_t pause);
int64_t game_repair_work(Fort *fort, int64_t amount);
/* A save is loaded: the same memory holds another world from now on. */
__declspec(dllexport) uint64_t game_world_load(World *world, uint64_t save);
/* The world goes, and a new one is made. `game_enter_reset` is hooked in its middle. */
__declspec(dllexport) void game_world_delete(World *world);
void game_enter_reset(World *world);
/* The name of a hooked function that this game doesn't have. */
__declspec(dllexport) extern char game_missing[32];
}

/* What the next call of a function on this thread does wrong, after it changed the world. */
enum Mood { CALM, THROW, RAISE };
extern thread_local Mood stock_mood, batch_mood, hourly_mood, fort_mood;
/* The next `game_set_stock` on this thread waits for this before it writes. */
extern thread_local const std::atomic<bool> *stock_waits_for;
/* The next `game_set_stock` on this thread does this between its two writes. */
extern thread_local const std::function<void()> *stock_does;
/* The next change of a fort on this thread does this first. */
extern thread_local const std::function<void()> *fort_does;
extern thread_local uint32_t granted_row;
struct Refused { int64_t token; };
constexpr DWORD RAISED = 0xE0001234;
extern std::atomic<int64_t> cleaned, begun;

/* How the world stood when hours ended. */
/* `later`: what the game did to its forts behind the hour's end and before the next update. An hour may be read after that. */
struct Hour { std::vector<int64_t> least, most, forts; std::vector<uint64_t> strikes; std::vector<std::pair<uint32_t, int64_t>> later; };
enum FortWork : uint32_t { BUILT, RAZED, DRILLED, REPAIRED };
struct Work { FortWork how; uint32_t row; int64_t amount; };
struct Truth {
    std::vector<Work> works;                  /* by the game's own thread, in order */
    std::map<int32_t, Hour> hours;
    std::atomic<uint64_t> struck[STRIKERS];   /* the last strike of each striker that has returned */
    std::atomic<uint64_t> wrong{0};           /* results that weren't the game's own */
    bool ends_with_update = false;            /* the hour is read straight after the update, not after its batch */
};
extern Truth truth;

/* One hour as the game's own thread plays it: a batch with the hourly update between other commands, and two
 * batches without. */
void play_hour();
/* Remembers how the world stands at the end of its hour. */
void note_hour();
/* What a world is made of, by the number of its save. */
int64_t saved_stock(uint64_t save, uint32_t row);
int64_t saved_level(uint64_t save, uint32_t row);
/* Checked calls. */
void set_stock(uint32_t row, int64_t amount, uint64_t pause);
void strike(uint32_t striker, uint64_t serial);
void forecast(uint32_t row);
void grant(uint32_t row, int64_t amount);
/* Only within a batch. */
void build(FortWork how, uint32_t row, int64_t amount);

/* Threads of the game that never enter a batch, for as long as this lives. */
struct Crowd {
    std::atomic<bool> stop{false};
    std::vector<std::atomic<uint64_t>> calls;   /* rounds each thread has made */
    std::vector<std::thread> threads;
    explicit Crowd(uint32_t strikers = 3, uint32_t first = 1);
    ~Crowd() { end(); }
    void end() { stop = true; for (auto &t : threads) if (t.joinable()) t.join(); }
};

/* Looks every millisecond. */
template <class F> bool wait_until(F done, DWORD patience = 10000) {
    for (ULONGLONG until = GetTickCount64() + patience; !done(); Sleep(1)) if (GetTickCount64() > until) return false;
    return true;
}
void check(bool ok, const char *format, ...);
extern int failures;
