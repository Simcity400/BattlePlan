#include <atomic>
#include <chrono>
#include <csetjmp>
#include <csignal>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <map>
#include <random>
#include <set>
#include <string>
#include <string_view>
#include <sys/wait.h>
#include <thread>
#include <unistd.h>
#include <vector>
#include <x86intrin.h>

constexpr uint32_t ROWS = 300, FORTS = 70, QUIET_ROW = ROWS - 1, STRIKERS = 16;
struct Country { uint32_t row, unused; volatile int64_t stock, mirror; char rest[40]; };
struct Fort { uint32_t row, unused; volatile int64_t level, mirror; char rest[40]; };
struct World { int32_t hour; uint32_t count; Country *countries; Fort *forts; uint32_t fort_count, wants_loads; uint64_t more[8]; };
static_assert(sizeof(Country) == 64 && sizeof(Fort) == 64 && offsetof(World, forts) == 16 && offsetof(World, wants_loads) == 28);
struct Seal { uint64_t unused[2]; uint32_t mark; uint16_t number; uint8_t eighth; };
static_assert(offsetof(Seal, mark) == 0x10 && offsetof(Seal, number) == 0x14 && offsetof(Seal, eighth) == 0x16);
struct Commands { std::function<void()> run; uint64_t token; };

static Country countries[ROWS];
static Fort forts[FORTS];
#define HIDDEN extern "C" __attribute__((visibility("hidden")))
#define GAME HIDDEN __attribute__((noinline))
HIDDEN World game_world;
World game_world = {100, ROWS, countries, forts, FORTS, 0, {}};

HIDDEN uint64_t game_batch(Commands *commands);
HIDDEN void game_hourly(World *world, Commands *commands);
HIDDEN int64_t game_set_stock(Country *country, int64_t amount, uint64_t pause);
HIDDEN Country *game_grant(World *world, int64_t amount), *game_enter_grant(World *world, int64_t amount);
HIDDEN void game_levy(World *world, int64_t amount);
HIDDEN int64_t game_enter_tribute(Country *country, int64_t amount, uint64_t pause);
HIDDEN void game_enter_rename(Country *country, const char *name, uint64_t length);
HIDDEN double game_strike(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six);
HIDDEN float game_forecast(Country *country, float factor);
HIDDEN int64_t game_enter_drill(Fort *fort, int64_t amount), game_enter_build(Fort *fort, int64_t amount), game_raze(Fort *fort, const int64_t *level);
HIDDEN int64_t game_enter_repair(Fort *fort, int64_t amount, void *const *table), game_change_fort(Fort *fort, int64_t amount, uint64_t how);
HIDDEN uint64_t game_look(uint64_t value), game_look_odd(uint64_t value), game_enter_passage(uint64_t value), game_enter_survey(uint64_t value);
HIDDEN int64_t game_enlist(Country *country, int64_t amount, uint64_t pause), game_muster(Country *country, int64_t amount);
HIDDEN uint64_t game_settle(Country *country, int64_t amount, uint64_t three, uint64_t four, uint64_t five, uint64_t six);
HIDDEN uint64_t game_decree(uint32_t striker, uint64_t number, int32_t shift, Seal *const *seal), game_enter_proclaim(Country *country, int64_t amount);
HIDDEN void game_enter_reset(World *world), game_world_delete(World *world);
HIDDEN uint64_t game_world_load(World *world, uint64_t save);

struct Hour { std::vector<int64_t> least, most; std::vector<std::set<int64_t>> forts; };
static std::map<int32_t, Hour> &hours = *new std::map<int32_t, Hour>;
static std::atomic<uint64_t> wrong{0}, struck[STRIKERS], decreed[STRIKERS], renamed[STRIKERS];
static std::atomic<int64_t> begun{0}, cleaned{0};
static std::atomic<bool> busy[ROWS];
struct Cleanup { Cleanup() { begun++; } ~Cleanup() { cleaned++; } };
struct Refused { int64_t token; };
static thread_local bool throws;
static thread_local uint32_t granted_row;
static thread_local const std::function<void()> *stock_does;

static void pause_for(uint64_t times) { while (times--) _mm_pause(); }
static void sleep_ms(int ms) { std::this_thread::sleep_for(std::chrono::milliseconds(ms)); }
static void expect(bool ok) { if (!ok) wrong++; }

GAME uint64_t batch_works(Commands *commands) {
    Cleanup cleanup;
    commands->run();
    return commands->token * 3;
}
static void note_most() {
    auto last = hours.find(game_world.hour);
    if (last == hours.end() || !last->second.most.empty()) return;
    for (auto &c : countries) last->second.most.push_back((int64_t)c.stock);
}
GAME void hourly_works(World *world, Commands *commands) {
    Cleanup cleanup;
    note_most();
    world->hour = world->hour + 1;
    commands->run();
}
struct Row {
    std::atomic<bool> &held;
    explicit Row(uint32_t row) : held(busy[row]) { while (held.exchange(true, std::memory_order_acquire)) _mm_pause(); }
    ~Row() { held.store(false, std::memory_order_release); }
};
GAME int64_t add_stock_works(Country *country, int64_t amount, uint64_t pause) {
    Cleanup cleanup;
    int64_t stock;
    {
        Row row(country->row);
        stock = country->stock + amount;
        country->stock = stock;
        pause_for(pause);
        if (auto now = stock_does) { stock_does = nullptr; (*now)(); }
        country->mirror = -stock;
    }
    if (throws) { throws = false; throw Refused{stock}; }
    return stock;
}
GAME Country *grant_works(World *world, int64_t amount) {
    Country *country = &world->countries[granted_row];
    add_stock_works(country, amount, 10);
    return country;
}
GAME void levy_works(World *, int64_t amount) { for (uint32_t row = 0; row < ROWS; row += 100) add_stock_works(&countries[row], amount, 10); }
GAME int64_t tribute_works(Country *country, int64_t amount, uint64_t pause) { return add_stock_works(country, amount, pause); }
GAME void rename_works(Country *country, const char *name, uint64_t length) {
    Row row(country->row);
    memcpy(country->rest, name, length < sizeof country->rest ? length : sizeof country->rest);
}
GAME double strike_works(uint32_t thread, uint64_t serial, double damage, float accuracy, int32_t shift, uint64_t five, uint64_t six) {
    Cleanup cleanup;
    return damage * accuracy + shift + (double)(five + six) + (double)serial + thread;
}
static int64_t change_fort(Fort *fort, int64_t level) {
    fort->level = level;
    pause_for(20);
    fort->mirror = -level;
    return level;
}
GAME int64_t drill_works(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + amount); }
GAME int64_t widen_works(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + amount); }
static int64_t repair_works(Fort *fort, int64_t amount) { return change_fort(fort, fort->level + 2 * amount); }
GAME uint64_t survey_works(uint64_t value) { return value * 5; }
GAME int64_t enlist_works(Country *country, int64_t amount, uint64_t pause) { return add_stock_works(country, amount, pause) * 2; }
GAME uint64_t decree_works(uint32_t striker, uint64_t number, int32_t shift, Seal *const *seal) { return number * 5 + striker + (uint64_t)(int64_t)shift + (uint64_t)seal; }
GAME uint64_t proclaim_works(Country *country, int64_t amount) { return country->row + (uint64_t)amount; }
GAME int64_t muster_works(Country *country, int64_t amount) { return add_stock_works(country, amount, 0); }
GAME uint64_t settle_works(Country *country, int64_t amount, uint64_t three, uint64_t four, uint64_t five, uint64_t six) {
    Cleanup cleanup;
    if (amount) add_stock_works(country, amount, 0);
    return country->row + three * 3 + four * 5 + five * 7 + six * 11;
}

static int64_t saved_stock(uint64_t save, uint32_t row) { return (int64_t)(save * 1000000 + row * 7); }
static int64_t saved_level(uint64_t save, uint32_t row) { return (int64_t)(save * 5000 + row * 3); }
static void put_everywhere(int64_t (*stock)(uint64_t, uint32_t), int64_t (*level)(uint64_t, uint32_t), uint64_t save) {
    for (uint32_t i = 0; i < ROWS; i++) { Row row(i); countries[i].stock = stock(save, i); _mm_pause(); countries[i].mirror = -stock(save, i); }
    for (uint32_t i = 0; i < FORTS; i++) change_fort(&forts[i], level(save, i));
}
static int64_t nothing(uint64_t, uint32_t) { return 0; }
GAME void reset_works(World *) { put_everywhere(nothing, nothing, 0); }
GAME void delete_works(World *) { for (auto &f : forts) f.level = 0x5555555555555555; }
GAME uint64_t load_works(World *, uint64_t save) { put_everywhere(saved_stock, saved_level, save); return save; }

static void set_stock(uint32_t row, int64_t amount, uint64_t pause) { expect(game_set_stock(&countries[row], amount, pause) >= amount); }
static void grant(uint32_t row, int64_t amount) {
    granted_row = row;
    expect((amount % 2 ? game_grant : game_enter_grant)(&game_world, amount) == &countries[row]);
}
static void strike(uint32_t striker) {
    uint64_t serial = struck[striker] + 1;
    double damage = (double)serial / 7;
    double result = game_strike(striker, serial, damage, 0.75f, -(int32_t)(serial % 1000), 5, 0xffffffff00000006);
    expect(result == damage * 0.75f - (double)(serial % 1000) + (double)(5 + 0xffffffff00000006) + (double)serial + striker);
    struck[striker] = serial;
}
static void decree(uint32_t striker) {
    static Seal seals[STRIKERS];
    static Seal *held[STRIKERS];
    Seal *const nowhere = (Seal *)0x1000;
    uint64_t number = decreed[striker] + 1;
    int32_t shift = (int32_t)(number % 1000);
    seals[striker] = {{0, 0}, (uint32_t)number * 3, (uint16_t)number, (uint8_t)(number >> 3)};
    held[striker] = number % 11 ? &seals[striker] : nowhere;
    Seal *const *seal = number % 5 == 0 ? nullptr : number % 7 == 0 ? (Seal *const *)nowhere : &held[striker];
    expect(game_decree(striker, number, shift, seal) == number * 5 + striker + (uint64_t)shift + (uint64_t)seal);
    decreed[striker] = number;
}
static void settle(uint32_t row, int64_t amount) { expect(game_settle(&countries[row], amount, 1ull << 40, 2, 3ull << 33, 4) == row + (3ull << 40) + 10 + (21ull << 33) + 44); }
static void give_name(uint32_t striker, uint32_t row) {
    char name[80];
    int length = snprintf(name, sizeof name, "%u/%llu ", striker, (unsigned long long)++renamed[striker]);
    Commands naming{[&] { game_enter_rename(&countries[row], name, (uint64_t)length); }, 1};
    game_batch(&naming);
}
static void look(uint64_t value) {
    expect(game_look(value) == value + 1 && game_look_odd(value) == value + 1 && game_enter_passage(value) == value * 3 + 7 && game_enter_survey(value) == value * 5);
}

enum FortWork { BUILT, RAZED, DRILLED, REPAIRED, WIDENED, LOOKED_AT, FORT_WORKS };
static void work_on_a_fort(FortWork how, uint32_t row, int64_t amount) {
    static void *table[0x90 / 8 + 1];
    table[0x90 / 8] = (void *)repair_works;
    Fort *fort = &forts[row];
    int64_t before = fort->level, wanted = how == RAZED ? amount : how == LOOKED_AT ? before : before + (how == REPAIRED ? 2 * amount : amount), got = 0;
    switch (how) {
        case BUILT: got = game_enter_build(fort, amount); break;
        case RAZED: got = game_raze(fort, &amount); break;
        case DRILLED: got = game_enter_drill(fort, amount); break;
        case REPAIRED: got = game_enter_repair(fort, amount, table); break;
        case WIDENED: got = game_change_fort(fort, amount, 1); break;
        default: got = game_change_fort(fort, 0, 0); break;
    }
    expect(got == wanted && fort->level == wanted && fort->mirror == -wanted);
    auto hour = hours.find(game_world.hour);
    if (hour != hours.end()) hour->second.forts[row].insert(wanted);
}
static std::minstd_rand &dice() { static std::minstd_rand of_the_player(7); return of_the_player; }
static bool names_no_row() { return game_world.hour % 4 == 0; }
static void work_on_forts() {
    for (int i = 0; i < 4; i++) {
        auto how = (FortWork)(dice()() % FORT_WORKS);
        uint32_t row = dice()() % FORTS;
        work_on_a_fort(how == WIDENED && !names_no_row() ? LOOKED_AT : how, row, 1 + dice()() % 99);
    }
}
static uint32_t some_row() { return dice()() % QUIET_ROW; }
static void note_hour() {
    Hour hour;
    for (auto &c : countries) hour.least.push_back((int64_t)c.stock);
    for (auto &f : forts) hour.forts.push_back({(int64_t)f.level});
    hours[game_world.hour] = std::move(hour);
}
static void play_hour() {
    Commands update{[] {
        for (int i = 0; i < 5; i++) { set_stock(some_row(), 1, 20); game_enlist(&countries[some_row()], 1, 0); settle(some_row(), i == 3); }
        if (game_world.hour % 24 == 0) for (uint32_t row = 0; row < QUIET_ROW; row++) game_muster(&countries[row], 1);
        work_on_forts();
    }, 0};
    Commands with_update{[&] {
        set_stock(some_row(), 1, 20);
        game_hourly(&game_world, &update);
        game_enter_tribute(&countries[some_row()], 1, 20);
        strike(0);
        decree(0);
        note_hour();
    }, 14};
    expect(game_batch(&with_update) == 42);
    Commands other{[] {
        work_on_forts();
        uint32_t row = some_row();
        expect(game_forecast(&countries[row], 0.25f) == (float)row * 0.25f + 0.5f);
        grant(some_row(), 1);
        if (names_no_row()) grant(some_row(), 2);
        look(row);
        expect(game_enter_proclaim(&countries[row], 3) == row + 3);
        if (game_world.hour % 8 == 0) game_levy(&game_world, 1);
    }, 5};
    for (int i = 0; i < 2; i++) expect(game_batch(&other) == 15);
}
static void play(int count) { while (count--) { play_hour(); sleep_ms(1); } }

struct Threads {
    std::atomic<bool> stop{false};
    std::vector<std::thread> all;
    void end() { stop = true; for (auto &t : all) t.join(); all.clear(); stop = false; }
};
static Threads &player = *new Threads, &crowd = *new Threads, &batchers = *new Threads, &sitter = *new Threads;
static void crowds(uint32_t striker) {
    std::minstd_rand random(striker);
    for (uint64_t turn = 1; !crowd.stop; turn++) {
        set_stock(random() % QUIET_ROW, 1, 200);
        strike(striker);
        if (turn % 4 == 0) decree(striker);
        settle(random() % QUIET_ROW, turn % 4 == 0);
        if (turn % 8 == 0) game_enter_tribute(&countries[random() % QUIET_ROW], 1, 10);
        if (turn % 16 == 0) give_name(striker, random() % QUIET_ROW);
        pause_for(random() % 2000);
    }
}
static void gives_commands(uint32_t number) {
    std::minstd_rand random(number + 1);
    while (!batchers.stop) {
        Commands inner{[&] { set_stock(random() % QUIET_ROW, 1, random() % 300); }, 2};
        Commands outer{[&] { set_stock(random() % QUIET_ROW, 1, 50); if (random() % 4 == 0) game_batch(&inner); pause_for(random() % 20000); }, 5};
        game_batch(&outer);
        pause_for(random() % 3000);
    }
}

static void load(uint64_t save) {
    Commands commands{[&] {
        note_most();
        game_world_delete(&game_world);
        game_enter_reset(&game_world);
        expect(game_world_load(&game_world, save) == save);
        game_world.hour = game_world.hour + 1000;
    }, 1};
    game_batch(&commands);
}
static int throw_through(int depth) {
    int caught = 0;
    auto catching = [&](int here, auto call) { if (here != depth) { call(); return; } try { call(); } catch (const Refused &) { caught++; } };
    Commands update{[&] { throws = true; catching(1, [] { game_set_stock(&countries[QUIET_ROW], 1000, 0); }); }, 0};
    Commands commands{[&] { catching(2, [&] { game_hourly(&game_world, &update); }); note_hour(); }, 1};
    catching(3, [&] { game_batch(&commands); });
    if (depth == 3) note_hour();
    return caught;
}
static void play_blind(int count) {
    for (int i = 0; i < count; i++) {
        Commands update{[] {}, 0}, sees{[] { game_world.countries = countries; }, 1};
        Commands blind{[&] { game_hourly(&game_world, &update); note_hour(); game_world.countries = (Country *)0x1000; }, 1};
        game_batch(&blind);
        sleep_ms(20);
        game_batch(&sees);
    }
}
static std::atomic<bool> sits{false}, goes{false};
static void hold() {
    sits = goes = false;
    sitter.all.emplace_back([] {
        std::function<void()> waits = [] { sits = true; while (!goes) sleep_ms(1); };
        stock_does = &waits;
        set_stock(QUIET_ROW, 5, 0);
    });
    while (!sits) sleep_ms(1);
}

static sigjmp_buf back;
static volatile sig_atomic_t faulted;
static void catches_fault(int, siginfo_t *, void *) { faulted = faulted + 1; siglongjmp(back, 1); }
static int make_faults(int count) {
    static volatile int *volatile nowhere = (volatile int *)24;
    faulted = 0;
    for (volatile int i = 0; i < count; i = i + 1) { if (!sigsetjmp(back, 1)) *nowhere = 1; if (i % 50 == 0) sleep_ms(1); }
    return faulted;
}
static int fork_a_child() {
    pid_t child = fork();
    if (!child) {
        for (int i = 0; i < 100; i++) { game_set_stock(&countries[QUIET_ROW], 1, 0); strike(0); }
        for (int i = 0; i < 5; i++) play_hour();
        _exit(wrong ? 1 : 0);
    }
    for (int waited = 0, code; waited < 10000; waited += 10, sleep_ms(10)) if (waitpid(child, &code, WNOHANG) == child) return WIFEXITED(code) ? WEXITSTATUS(code) : 99;
    kill(child, SIGKILL);
    waitpid(child, nullptr, 0);
    return 98;
}
static int is_clean(const char *of_ours) {
    int link = -1, library = -1;
    char line[200];
    if (sscanf(of_ours, "%d %d", &link, &library) != 2) return -1;
    snprintf(line, sizeof line, "test -z \"$LD_PRELOAD$BATTLEPLAN_COLLECTOR\" && test ! -e /proc/self/fd/%d && test ! -e /proc/self/fd/%d", link, library);
    return system(line);
}

static int write_truth(const char *path) {
    FILE *file = fopen(path, "w");
    if (!file) return 1;
    for (auto &[number, hour] : hours) {
        fprintf(file, "0 0 %d", number);
        for (uint32_t i = 0; i < ROWS; i++) fprintf(file, " %lld,%lld", (long long)hour.least[i], (long long)(hour.most.empty() ? (int64_t)countries[i].stock : hour.most[i]));
        for (auto &levels : hour.forts) { char before = ' '; for (int64_t level : levels) { fprintf(file, "%c%lld", before, (long long)level); before = '/'; } }
        fputc('\n', file);
    }
    return fclose(file);
}

static void answer(long long number) { printf("ok %lld\n", number); fflush(stdout); }
int main() {
    struct sigaction own {};
    own.sa_sigaction = catches_fault;
    own.sa_flags = SA_SIGINFO;
    sigaction(SIGSEGV, &own, nullptr);
    for (uint32_t i = 0; i < ROWS; i++) countries[i].row = i;
    for (uint32_t i = 0; i < FORTS; i++) forts[i].row = i;
    printf("plays %d\n", (int)getpid());
    fflush(stdout);
    char line[2048];
    while (fgets(line, sizeof line, stdin)) {
        char order[32] = "", rest[2000] = "";
        sscanf(line, "%31s %1999[^\n]", order, rest);
        std::string_view wish = order;
        int number = atoi(rest);
        if (wish == "hours") { play(number); answer(game_world.hour); }
        else if (wish == "play") { player.all.emplace_back([] { while (!player.stop) play(1); }); answer(0); }
        else if (wish == "rest") { player.end(); answer(game_world.hour); }
        else if (wish == "crowd") { crowd.end(); for (int i = 1; i <= number; i++) crowd.all.emplace_back(crowds, i); answer(number); }
        else if (wish == "batches") { batchers.end(); for (int i = 1; i <= number; i++) batchers.all.emplace_back(gives_commands, i); answer(number); }
        else if (wish == "load") { load((uint64_t)number); answer(game_world.hour); }
        else if (wish == "throw") answer(throw_through(number));
        else if (wish == "blind") { play_blind(number); answer(game_world.hour); }
        else if (wish == "hold") { hold(); answer(0); }
        else if (wish == "release") { goes = true; sitter.end(); answer(0); }
        else if (wish == "faults") answer(make_faults(number));
        else if (wish == "fork") answer(fork_a_child());
        else if (wish == "clean") answer(is_clean(rest));
        else if (wish == "truth") answer(write_truth(rest));
        else if (wish == "check") answer((long long)wrong + (begun - cleaned) * 1000000);
        else if (wish == "quit") exit(number);
        else answer(-1);
    }
    return 0;
}
