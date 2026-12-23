#include "game.h"
#include <cstdarg>
#include <random>

static Country countries[ROWS];
static Fort forts[FORTS];
World game_world = {0, ROWS, countries, forts, FORTS, 0};
char game_missing[32];
thread_local Mood stock_mood, batch_mood, hourly_mood, fort_mood;
thread_local const std::atomic<bool> *stock_waits_for;
thread_local const std::function<void()> *stock_does, *fort_does;
thread_local uint32_t granted_row;
std::atomic<int64_t> cleaned, begun;
Truth truth;
static const bool numbered = [] { for (uint32_t i = 0; i < ROWS; i++) countries[i].row = i; for (uint32_t i = 0; i < FORTS; i++) forts[i].row = i; return true; }();

struct Cleanup { Cleanup() { begun++; } ~Cleanup() { cleaned++; } };
static void act_out(Mood &mood, int64_t token) {
    Mood now = mood;
    mood = CALM;
    if (now == THROW) throw Refused{token};
    if (now == RAISE) RaiseException(RAISED, 0, 0, nullptr);
}
#define GAME __attribute__((noinline))

GAME uint64_t game_batch(Commands *commands) {
    Cleanup cleanup;
    commands->run();
    act_out(batch_mood, 1);
    return commands->token * 3;
}
GAME void game_hourly(World *world, Commands *commands) {
    Cleanup cleanup;
    /* Whatever hour is read from now on, it isn't the last one. */
    auto last = truth.hours.find(world->hour);
    if (last != truth.hours.end()) for (auto &c : countries) last->second.most.push_back((int64_t)c.stock);
    world->hour = world->hour + 1;
    commands->run();
    act_out(hourly_mood, 2);
}
GAME int64_t game_add_stock(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    /* Game threads that share a country take turns. */
    static std::atomic_flag busy[ROWS];
    if (stock_waits_for) while (!*stock_waits_for) YieldProcessor();
    stock_waits_for = nullptr;
    while (busy[country->row].test_and_set(std::memory_order_acquire)) YieldProcessor();
    int64_t stock = country->stock + amount;
    country->stock = stock;
    for (uint64_t i = 0; i < pause; i++) YieldProcessor();
    if (auto now = stock_does) { stock_does = nullptr; (*now)(); }
    country->mirror = -stock;
    busy[country->row].clear(std::memory_order_release);
    act_out(stock_mood, stock);
    return stock;
}
/* Only a tribute ends in this one. Were it `game_add_stock`, every writer's work would be watched because of the tribute. */
extern "C" GAME int64_t game_pay(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    return game_add_stock(country, amount, pause);
}
GAME Country *game_grant(World *world, int64_t amount) {
    Country *country = &world->countries[granted_row];
    game_add_stock(country, amount, 10);
    return country;
}
GAME void game_levy(World *world, int64_t amount) { for (uint32_t row = 0; row < world->count; row += 100) game_add_stock(&world->countries[row], amount, 10); }
GAME void game_rename(Country *country, const char *name, uint64_t length) { memcpy(country->rest, name, length < sizeof country->rest ? length : sizeof country->rest); }
GAME double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six) {
    Cleanup cleanup;
    return damage * accuracy + shift + (double)(five + six) + (double)serial + thread;
}
static int64_t change_fort(Fort *fort, int64_t level) {
    Cleanup cleanup;
    if (auto now = fort_does) { fort_does = nullptr; (*now)(); }
    fort->level = level;
    for (int i = 0; i < 20; i++) YieldProcessor();
    fort->mirror = -level;
    act_out(fort_mood, level);
    return level;
}
extern "C" GAME int64_t game_drill_work(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + amount); }
extern "C" GAME int64_t game_repair_work(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + 2 * amount); }

int64_t saved_stock(uint64_t save, uint32_t row) { return (int64_t)(save * 1000000 + row * 7); }
int64_t saved_level(uint64_t save, uint32_t row) { return (int64_t)(save * 5000 + row * 3); }
extern "C" GAME void game_fill_world(World *world) {
    for (uint32_t i = 0; i < world->count; i++) { world->countries[i].stock = 0; world->countries[i].mirror = 0; }
    for (uint32_t i = 0; i < world->fort_count; i++) { world->forts[i].level = 0; world->forts[i].mirror = 0; }
}
/* The hour stays, as when somebody loads the save of the hour he is in. */
GAME uint64_t game_world_load(World *world, uint64_t save) {
    for (uint32_t i = 0; i < world->count; i++) { world->countries[i].stock = saved_stock(save, i); YieldProcessor(); world->countries[i].mirror = -saved_stock(save, i); }
    for (uint32_t i = 0; i < world->fort_count; i++) { world->forts[i].level = saved_level(save, i); world->forts[i].mirror = -saved_level(save, i); }
    return save;
}
GAME void game_world_delete(World *world) {
    for (uint32_t i = 0; i < world->count; i++) world->countries[i].stock = 0x5555555555555555;
    for (uint32_t i = 0; i < world->fort_count; i++) world->forts[i].level = 0x5555555555555555;
}
GAME float game_forecast(Country *country, float factor) { return (float)country->row * factor + 0.5f; }

void set_stock(uint32_t row, int64_t amount, uint64_t pause) { if (game_set_stock(&countries[row], amount, pause) < amount) truth.wrong++; }
void grant(uint32_t row, int64_t amount) { granted_row = row; if (game_grant(&game_world, amount) != &countries[row]) truth.wrong++; }
void strike(uint32_t striker, uint64_t serial) {
    double damage = (double)serial / 7;
    double result = game_strike(striker, serial, damage, 0.75f, -(int32_t)(serial % 1000), 5, 0xffffffff00000006);
    if (result != damage * 0.75f - (double)(serial % 1000) + (double)(5 + 0xffffffff00000006) + (double)serial + striker) truth.wrong++;
    truth.struck[striker] = serial;
}
void forecast(uint32_t row) { if (game_forecast(&countries[row], 0.25f) != (float)row * 0.25f + 0.5f) truth.wrong++; }

void note_hour() {
    Hour hour;
    for (auto &c : countries) hour.least.push_back((int64_t)c.stock);
    for (auto &s : truth.struck) hour.strikes.push_back(s);
    for (auto &f : forts) hour.forts.push_back((int64_t)f.level);
    truth.hours[game_world.hour] = std::move(hour);
}

/* What the game's own thread builds and tears down, each time through another kind of hook. */
void build(FortWork how, uint32_t row, int64_t amount) {
    static void *table[0x90 / 8 + 1];
    table[0x90 / 8] = (void *)game_repair_work;
    Fort *fort = &forts[row];
    int64_t before = fort->level, wanted = how == RAZED ? amount : before + (how == REPAIRED ? 2 * amount : amount), got = 0;
    switch (how) {
        case BUILT: got = game_enter_build(fort, amount); break;
        case RAZED: got = game_raze(fort, &amount); break;
        case DRILLED: got = game_enter_drill(fort, amount); break;
        case REPAIRED: got = game_enter_repair(fort, amount, table); break;
    }
    if (got != wanted || fort->level != wanted || fort->mirror != -wanted) truth.wrong++;
    truth.works.push_back({how, row, amount});
    auto hour = truth.hours.find(game_world.hour);
    if (hour != truth.hours.end()) hour->second.later.push_back({row, wanted});
}
static void work_on_forts() {
    static std::minstd_rand random(11);
    for (int i = 0; i < 4; i++) build((FortWork)(random() % 4), random() % FORTS, (int64_t)(random() % 100));
}
static uint32_t some_row() { static std::minstd_rand random(7); return (uint32_t)(random() % QUIET_ROW); }
void play_hour() {
    Commands update{[&] {
        for (int i = 0; i < 5; i++) set_stock(some_row(), 1, 20);
        work_on_forts();
        if (truth.ends_with_update) note_hour();
    }, 0};
    Commands with_update{[&] {
        set_stock(some_row(), 1, 20);
        game_hourly(&game_world, &update);
        set_stock(some_row(), 1, 20);
        strike(0, truth.struck[0] + 1);
        if (!truth.ends_with_update) note_hour();
    }, 14};
    if (game_batch(&with_update) != 42) truth.wrong++;
    Commands other{[&] { work_on_forts(); set_stock(some_row(), 1, 20); forecast(some_row()); grant(some_row(), 1); if (game_world.hour % 8 == 0) game_levy(&game_world, 1); }, 5};
    for (int i = 0; i < 2; i++) if (game_batch(&other) != 15) truth.wrong++;
}

Crowd::Crowd(uint32_t strikers, uint32_t first) : calls(strikers) {
    for (uint32_t t = first; t < first + strikers; t++) threads.emplace_back([this, t, first] {
        std::minstd_rand random(t);
        char name[80];
        uint64_t renames = 0;
        for (uint64_t serial = truth.struck[t] + 1; !stop; serial++) {
            set_stock(random() % QUIET_ROW, 1, 200);
            strike(t, serial);
            calls[t - first]++;
            if (serial % 16 == 0) {
                int length = snprintf(name, sizeof name, "%u/%llu %s", t, ++renames, &"abcdefghijklmnopqrstuvwxyz"[random() % 26]);
                game_rename(&countries[random() % ROWS], name, (uint64_t)length);
            }
            for (uint32_t i = random() % 2000; i; i--) YieldProcessor();
        }
    });
}

int failures;
void check(bool ok, const char *format, ...) {
    va_list rest;
    va_start(rest, format);
    printf(ok ? "PASS " : "FAIL ");
    vprintf(format, rest);
    printf("\n");
    va_end(rest);
    if (!ok) failures++;
}
