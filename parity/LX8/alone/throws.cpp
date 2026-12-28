#include <cstdint>
#include <stdexcept>

extern "C" uint64_t game_throws(uint64_t a, uint64_t b, uint64_t c) { throw std::runtime_error(a + b + c ? "the game's own" : "nothing"); }
extern "C" int game_catches(uint64_t (*function)(uint64_t, uint64_t, uint64_t), uint64_t a, uint64_t b, uint64_t c) {
    try { function(a, b, c); } catch (const std::runtime_error &) { return 1; }
    return 0;
}
