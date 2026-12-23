#include "host.h"
#include <memory>

/* As `game.S` reads and writes it: the registers in the processor's own order, RSP included. */
struct Registers { uint64_t general[16], flags, spare; uint64_t vectors[16][4]; };
struct State { Registers given, found; };
static_assert(offsetof(Registers, vectors) == 144 && offsetof(State, found) == 656);
extern "C" {
void game_full_house(State *);
void game_full_house_odd(State *);
void game_middle(Probe *);
extern uint8_t game_middle_site[], game_full_house_site[], game_full_house_odd_site[];
}

/* Carry, parity, adjust, zero, sign, direction and overflow set. */
constexpr uint64_t FLAGS = 0xed7;

struct Difference { bool general, flags, low, high; };
static Difference cross(void (*house)(State *)) {
    auto state = std::make_unique<State>();
    memset(state.get(), 0, sizeof *state);
    for (int i = 0; i < 16; i++) {
        state->given.general[i] = 0x1111111111111111ull * i + 0x77;
        for (int j = 0; j < 4; j++) state->given.vectors[i][j] = 0x0123456789abcdefull * (i * 4 + j + 1);
    }
    state->given.flags = FLAGS;
    house(state.get());
    Difference d{};
    d.general = memcmp(state->given.general, state->found.general, sizeof state->given.general) != 0;
    d.flags = (state->found.flags & FLAGS) != FLAGS;
    for (int i = 0; i < 16; i++) {
        d.low |= memcmp(state->given.vectors[i], state->found.vectors[i], 16) != 0;
        d.high |= memcmp(state->given.vectors[i] + 2, state->found.vectors[i] + 2, 16) != 0;
    }
    return d;
}

struct Samples { uint64_t count; double total, values[512], copy[512]; };
struct Distant { uint64_t count, refused, from; };

/* Taps the function in both stack alignments and adds up what the observer changed. */
struct Tapped {
    Difference seen{};
    bool worked = true;
    Tapped(Dll &dll, uint64_t observer, uint64_t tag) {
        for (auto [house, at] : {std::pair{game_full_house, (Bytes)game_full_house_site}, {game_full_house_odd, (Bytes)game_full_house_odd_site}}) {
            Difference bare = cross(house);
            Family family(dll);
            worked &= !bare.general && !bare.flags && !bare.low && !bare.high;
            worked &= family.add(Site{"full house", Tap, -1, at, nullptr}, observer, tag) && family.swap(true) == Done;
            Difference d = cross(house);
            seen.general |= d.general; seen.flags |= d.flags; seen.low |= d.low; seen.high |= d.high;
            worked &= family.swap(false) == Done && family.close() == 0;
        }
    }
    bool narrow_intact() const { return worked && !seen.general && !seen.flags && !seen.low; }
};

/* The fastest of many short runs, so that other programs don't count. */
static double nanoseconds_per_call() {
    constexpr int runs = 300, calls = 1000;
    static Probe probe;
    LARGE_INTEGER frequency, start, end;
    QueryPerformanceFrequency(&frequency);
    int64_t best = INT64_MAX;
    for (int run = 0; run < runs; run++) {
        QueryPerformanceCounter(&start);
        for (int i = 0; i < calls; i++) game_middle(&probe);
        QueryPerformanceCounter(&end);
        best = min(best, end.QuadPart - start.QuadPart);
    }
    return best * 1e9 / frequency.QuadPart / calls;
}

/* What a tap adds to one call of the game's function. */
static double cost(Dll &dll, const char *observer, uint64_t tag) {
    Family family(dll);
    family.add(Site{"cost", Tap, -1, game_middle_site, nullptr}, dll.address(observer), tag);
    double bare = nanoseconds_per_call();
    family.swap(true);
    double tapped = nanoseconds_per_call();
    family.swap(false);
    family.close();
    return tapped - bare;
}

struct Observer { const char *name, *what; bool own_code_only; };

void keep_every_register(Dll &dll, bool old_cpu) {
    auto samples = std::make_unique<Samples>();
    for (auto &value : samples->values) value = 1.0;
    Distant distant{0, 0, 0x10000 - 32};
    for (auto &observer : {Observer{"lightly", "counts", true}, {"samples", "works on 512 numbers", true}, {"copy", "copies 4 KiB", false}, {"read", "makes a guarded read that faults", false}, {"trap", "traps", false}}) {
        bool distant_read = !strcmp(observer.name, "read");
        uint64_t tag = distant_read ? (uint64_t)&distant : (uint64_t)samples.get();
        auto &count = distant_read ? distant.count : samples->count;
        count = distant.refused = 0;
        Tapped direct(dll, dll.address((std::string("hooks_observe_") + observer.name).c_str()), tag);
        Tapped kept(dll, dll.address((std::string("hooks_keep_") + observer.name).c_str()), tag);
        bool counted = count == 4 && (!distant_read || distant.refused == 4);
        check(counted && direct.narrow_intact(), "an observer that %s: 15 registers, RSP, the flags and XMM0 to XMM15 intact on both stack alignments", observer.what);
        if (old_cpu && observer.own_code_only) check(!direct.seen.high, "an observer that %s: upper halves of YMM0 to YMM15 intact, called directly", observer.what);
        else printf("     called directly it %s the upper halves\n", direct.seen.high ? "DESTROYS" : "keeps");
        check(kept.narrow_intact() && !kept.seen.high, "an observer that %s: upper halves of YMM0 to YMM15 intact, behind the wide entry", observer.what);
    }
    printf("     a tap costs %.1f ns, behind the wide entry %.1f ns\n", cost(dll, "hooks_observe_lightly", (uint64_t)samples.get()), cost(dll, "hooks_keep_lightly", (uint64_t)samples.get()));
}
