#include "game.h"
#include <cstdarg>
#include <random>

static Country countries[ROWS];
static Fort forts[FORTS];
World game_world = {0, ROWS, countries, forts, FORTS, 0, 0, 0, 1, nullptr, 0, {0}};
char game_missing[32];
thread_local Mood stock_mood, batch_mood, hourly_mood, fort_mood;
thread_local const std::atomic<bool> *stock_waits_for;
thread_local const std::function<void()> *stock_does, *fort_does, *forecast_does;
thread_local uint32_t granted_row;
std::atomic<int64_t> cleaned, begun;
Truth truth;
static const bool numbered = [] { for (uint32_t i = 0; i < ROWS; i++) countries[i].row = i; for (uint32_t i = 0; i < FORTS; i++) forts[i].row = i; return true; }();

thread_local Country own_country = {OWN_ROW, 0, 0, 0, {0}};
uint32_t game_own_place[2];
extern "C" ULONG _tls_index;
static const bool own_is_placed = [] { game_own_place[0] = _tls_index; game_own_place[1] = (uint32_t)((uint8_t *)&own_country - ((uint8_t **)__readgsqword(0x58))[_tls_index]); return true; }();

static thread_local uint64_t batch_from = ~0ull, hour_from = ~0ull;
static thread_local uint32_t batches;
static thread_local bool has_noted;
static thread_local uint64_t command_from = ~0ull;
struct Begun { uint64_t before = command_from; Begun() { command_from = truth.goes_on ? ~0ull : truth.over.load(); } ~Begun() { command_from = before; } };
constexpr uint64_t IN_TIME = ~0ull;
static uint64_t late_for() { uint64_t over = truth.over; return !truth.goes_on && (command_from == over || (batches ? batch_from : hour_from) == over) ? over : IN_TIME; }
static void nothing_is_late(uint64_t end) {
    for (auto &row : truth.late_stock[end % ENDS]) row = 0;
    for (auto &one : truth.late_strikes[end % ENDS]) one = 0;
    for (auto &one : truth.late_decrees[end % ENDS]) one = 0;
}
struct InBatch { InBatch() { if (!batches++) batch_from = truth.over; } ~InBatch() { batches--; } };
uint64_t play_batch(Commands *commands) {
    uint64_t result;
    { InBatch in; result = game_batch(commands); }
    if (!batches && has_noted) { has_noted = false; nothing_is_late(truth.over + 1); hour_from = ++truth.over; truth.goes_on = false; }
    return result;
}

struct Cleanup { Cleanup() { begun++; } ~Cleanup() { cleaned++; } };
static void act_out(Mood &mood, int64_t token) {
    Mood now = mood;
    mood = CALM;
    if (now == THROW) throw Refused{token};
    if (now == RAISE) RaiseException(RAISED, 0, 0, nullptr);
}
#define GAME __attribute__((noinline))
#define ALONE(name) __declspec(code_seg(name)) GAME

ALONE("batch") uint64_t game_batch(Commands *commands) {
    Cleanup cleanup;
    commands->run();
    act_out(batch_mood, 1);
    return commands->token * 3;
}
GAME void game_hourly(World *world, Commands *commands) {
    Cleanup cleanup;
    auto last = truth.hours.find(world->hour);
    if (last != truth.hours.end()) {
        Hour &hour = last->second;
        for (auto &c : countries) { int64_t late = truth.late_stock[truth.over % ENDS][c.row]; hour.most.push_back((int64_t)c.stock); hour.newest.push_back(hour.most.back() - late); }
        for (uint32_t i = 0; i < STRIKERS; i++) {
            uint64_t strikes = truth.late_strikes[truth.over % ENDS][i], decrees = truth.late_decrees[truth.over % ENDS][i];
            hour.last_strikes.push_back(truth.begun_strikes[i] - strikes);
            hour.last_decrees.push_back(truth.begun_decrees[i] - decrees);
        }
    }
    world->hour = world->hour + 1;
    lay_clock();
    commands->run();
    act_out(hourly_mood, 2);
}
GAME int64_t game_add_stock(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    static std::atomic_flag busy[ROWS];
    if (stock_waits_for) while (!*stock_waits_for) YieldProcessor();
    stock_waits_for = nullptr;
    while (busy[country->row].test_and_set(std::memory_order_acquire)) YieldProcessor();
    int64_t stock = country->stock + amount;
    country->stock = stock;
    lay_first(country->row, stock);
    if (uint64_t end = late_for(); end != IN_TIME) truth.late_stock[end % ENDS][country->row] += amount;
    for (uint64_t i = 0; i < pause; i++) YieldProcessor();
    if (auto now = stock_does) { stock_does = nullptr; (*now)(); }
    country->mirror = -stock;
    lay_second(country->row, -stock);
    busy[country->row].clear(std::memory_order_release);
    act_out(stock_mood, stock);
    return stock;
}
extern "C" GAME int64_t game_pay(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    return game_add_stock(country, amount, pause);
}
GAME int64_t game_enlist(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    return game_add_stock(country, amount, pause) * 2;
}
GAME uint64_t game_decree(uint32_t striker, uint64_t number, int32_t shift, Seal *const *seal) {
    Cleanup cleanup;
    return number * 5 + striker + (uint64_t)(int64_t)shift + (uint64_t)seal;
}
extern "C" GAME uint64_t game_proclaim_work(Country *country, int64_t amount) {
    Cleanup cleanup;
    return country->row + (uint64_t)amount;
}
GAME int64_t game_muster(Country *country, int64_t amount) {
    Cleanup cleanup;
    return game_add_stock(country, amount, 0);
}
GAME uint64_t game_settle(Country *country, int64_t amount, uint64_t three, uint64_t four, uint64_t five, uint64_t six) {
    Cleanup cleanup;
    if (amount) game_add_stock(country, amount, 0);
    return country->row + three * 3 + four * 5 + five * 7 + six * 11;
}
GAME Country *game_grant(World *world, int64_t amount) {
    Country *country = &world->countries[granted_row];
    game_add_stock(country, amount, 10);
    return country;
}
GAME void game_levy(World *world, int64_t amount) { for (uint32_t row = 0; row < world->count; row += 100) game_add_stock(&world->countries[row], amount, 10); }
GAME void game_rename(Country *country, const char *name, uint64_t length) { memcpy(country->rest, name, length < sizeof country->rest ? length : sizeof country->rest); }
ALONE("strike") double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six) {
    Cleanup cleanup;
    return damage * accuracy + shift + (double)(five + six) + (double)serial + thread;
}
GAME uint64_t game_enroll(Roll *roll, uint64_t more) {
    Cleanup cleanup;
    roll->count += (uint32_t)more;
    return roll->count * 3ull;
}
GAME uint64_t game_quote(uint64_t what) {
    Cleanup cleanup;
    return what * 7;
}
static int64_t change_fort(Fort *fort, int64_t level) {
    Cleanup cleanup;
    if (auto now = fort_does) { fort_does = nullptr; (*now)(); }
    fort->level = level;
    lay_first(FIRST_FORT + fort->row, level);
    for (int i = 0; i < 20; i++) YieldProcessor();
    fort->mirror = -level;
    lay_second(FIRST_FORT + fort->row, -level);
    act_out(fort_mood, level);
    return level;
}
extern "C" GAME int64_t game_drill_work(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + amount); }
extern "C" GAME int64_t game_widen_work(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + amount); }
extern "C" GAME int64_t game_repair_work(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + 2 * amount); }

int64_t saved_stock(uint64_t save, uint32_t row) { return (int64_t)(save * 1000000 + row * 7); }
int64_t saved_level(uint64_t save, uint32_t row) { return (int64_t)(save * 5000 + row * 3); }
extern "C" GAME void game_fill_world(World *world) {
    for (uint32_t i = 0; i < world->count; i++) { world->countries[i].stock = 0; world->countries[i].mirror = 0; lay_first(i, 0); lay_second(i, 0); }
    for (uint32_t i = 0; i < world->fort_count; i++) { world->forts[i].level = 0; world->forts[i].mirror = 0; lay_first(FIRST_FORT + i, 0); lay_second(FIRST_FORT + i, 0); }
}
GAME uint64_t game_world_load(World *world, uint64_t save) {
    nothing_is_late(truth.over);
    lay_clock();
    for (uint32_t i = 0; i < world->count; i++) { world->countries[i].stock = saved_stock(save, i); YieldProcessor(); world->countries[i].mirror = -saved_stock(save, i); lay_first(i, saved_stock(save, i)); lay_second(i, -saved_stock(save, i)); }
    for (uint32_t i = 0; i < world->fort_count; i++) { world->forts[i].level = saved_level(save, i); world->forts[i].mirror = -saved_level(save, i); lay_first(FIRST_FORT + i, saved_level(save, i)); lay_second(FIRST_FORT + i, -saved_level(save, i)); }
    return save;
}
GAME void game_world_delete(World *world) {
    for (uint32_t i = 0; i < world->count; i++) world->countries[i].stock = 0x5555555555555555;
    for (uint32_t i = 0; i < world->fort_count; i++) world->forts[i].level = 0x5555555555555555;
}
GAME float game_forecast(Country *country, float factor) {
    if (auto now = forecast_does) { forecast_does = nullptr; (*now)(); }
    return (float)country->row * factor + 0.5f;
}

void set_stock(uint32_t row, int64_t amount, uint64_t pause) { Begun now; if (game_set_stock(&countries[row], amount, pause) < amount) truth.wrong++; }
void grant(uint32_t row, int64_t amount) { Begun now; granted_row = row; if (game_grant(&game_world, amount) != &countries[row]) truth.wrong++; }
void strike(uint32_t striker, uint64_t serial) {
    Begun now;
    truth.begun_strikes[striker] = serial;
    if (uint64_t end = late_for(); end != IN_TIME) truth.late_strikes[end % ENDS][striker]++;
    double damage = (double)serial / 7;
    double result = game_strike(striker, serial, damage, 0.75f, -(int32_t)(serial % 1000), 5, 0xffffffff00000006);
    if (result != damage * 0.75f - (double)(serial % 1000) + (double)(5 + 0xffffffff00000006) + (double)serial + striker) truth.wrong++;
    truth.struck[striker] = serial;
}
void forecast(uint32_t row) { if (game_forecast(&countries[row], 0.25f) != (float)row * 0.25f + 0.5f) truth.wrong++; }

void enlist(uint32_t row, int64_t amount) { Begun now; if (game_enlist(&countries[row], amount, 0) < 2 * amount) truth.wrong++; }
void decree(uint32_t striker) {
    Begun now;
    static Seal seals[STRIKERS];
    static Seal *held[STRIKERS];
    uint64_t number = truth.decreed[striker] + 1;
    int32_t shift = -(int32_t)(number % 1000);
    truth.begun_decrees[striker] = number;
    if (uint64_t end = late_for(); end != IN_TIME) truth.late_decrees[end % ENDS][striker]++;
    seals[striker] = {0, (uint32_t)truth.struck[striker], (uint16_t)number, (uint8_t)(number >> 3)};
    held[striker] = number % 11 ? &seals[striker] : (Seal *)NOWHERE;
    Seal *const *seal = number % 5 == 0 ? nullptr : number % 7 == 0 ? (Seal *const *)NOWHERE : &held[striker];
    if (game_decree(striker, number, shift, seal) != number * 5 + striker + (uint64_t)(int64_t)shift + (uint64_t)seal) truth.wrong++;
    truth.decreed[striker] = number;
}
void proclaim(uint32_t row, int64_t amount) { if (game_enter_proclaim(&countries[row], amount) != row + (uint64_t)amount) truth.wrong++; }
void muster(int64_t amount) { Begun now; game_enter_muster(countries, QUIET_ROW, amount); }
void settle(uint32_t row, int64_t amount) { Begun now; if (game_settle(&countries[row], amount, 1ull << 40, 2, 3ull << 33, 4) != row + (3ull << 40) + 10 + (21ull << 33) + 44) truth.wrong++; }

void note_hour() {
    Hour hour;
    for (auto &c : countries) hour.least.push_back((int64_t)c.stock);
    for (auto &s : truth.struck) hour.strikes.push_back(s);
    for (auto &d : truth.decreed) hour.decrees.push_back(d);
    for (auto &f : forts) hour.forts.push_back((int64_t)f.level);
    truth.goes_on = true;
    truth.hours[game_world.hour] = std::move(hour);
    nothing_is_late(truth.over);
    has_noted = true;
}

void build(FortWork how, uint32_t row, int64_t amount) {
    Begun now;
    static void *table[0x90 / 8 + 1];
    table[0x90 / 8] = (void *)game_repair_work;
    Fort *fort = &forts[row];
    int64_t before = fort->level, wanted = how == RAZED ? amount : before + (how == REPAIRED ? 2 * amount : amount), got = 0;
    switch (how) {
        case BUILT: got = game_enter_build(fort, amount); break;
        case RAZED: got = game_raze(fort, &amount); break;
        case DRILLED: got = game_enter_drill(fort, amount); break;
        case REPAIRED: got = game_enter_repair(fort, amount, table); break;
        case WIDENED: got = game_enter_widen(fort, amount); break;
    }
    if (how == BUILT || how == RAZED) { lay_first(FIRST_FORT + row, fort->level); lay_second(FIRST_FORT + row, fort->mirror); }
    if (got != wanted || fort->level != wanted || fort->mirror != -wanted) truth.wrong++;
    truth.works.push_back({how, row, amount});
    auto hour = truth.hours.find(game_world.hour);
    if (hour != truth.hours.end()) hour->second.later.push_back({row, wanted, late_for() != IN_TIME});
}
static void work_on_forts() {
    static std::minstd_rand random(11);
    for (int i = 0; i < 4; i++) build((FortWork)(random() % 5), random() % FORTS, (int64_t)(random() % 100));
}
static uint32_t some_row() { static std::minstd_rand random(7); return (uint32_t)(random() % QUIET_ROW); }
void play_hour() {
    Commands update{[&] {
        for (int i = 0; i < 5; i++) { set_stock(some_row(), 1, 20); enlist(some_row(), 1); settle(some_row(), i == 3); }
        if (game_world.hour % 24 == 0) muster(1);
        work_on_forts();
        if (truth.ends_with_update) note_hour();
    }, 0};
    Commands with_update{[&] {
        set_stock(some_row(), 1, 20);
        game_hourly(&game_world, &update);
        set_stock(some_row(), 1, 20);
        strike(0, truth.struck[0] + 1);
        decree(0);
        proclaim(some_row(), 7);
        if (!truth.ends_with_update) note_hour();
    }, 14};
    if (play_batch(&with_update) != 42) truth.wrong++;
    Commands other{[&] { work_on_forts(); set_stock(some_row(), 1, 20); forecast(some_row()); grant(some_row(), 1); if (game_world.hour % 8 == 0) game_levy(&game_world, 1); }, 5};
    for (int i = 0; i < 2; i++) if (play_batch(&other) != 15) truth.wrong++;
}

Crowd::Crowd(uint32_t strikers, uint32_t first) : calls(strikers) {
    for (uint32_t t = first; t < first + strikers; t++) threads.emplace_back([this, t, first] {
        std::minstd_rand random(t);
        char name[80];
        uint64_t renames = 0;
        for (uint64_t serial = truth.struck[t] + 1; !stop; serial++) {
            set_stock(random() % QUIET_ROW, 1, 200);
            strike(t, serial);
            decree(t);
            enlist(random() % QUIET_ROW, 1);
            settle(random() % QUIET_ROW, serial % 4 == 0);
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
