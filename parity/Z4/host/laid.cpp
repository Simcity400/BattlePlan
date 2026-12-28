#include "game.h"

uint8_t *game_image;
static uint8_t *countries, *statuses;
constexpr size_t IMAGE = 0x4000000, COUNTRY = 0x8000, STATUS = 0x1000, SLOTS = FIRST_FORT + 1 + FORTS;
namespace site { constexpr size_t GAME_STATE = 0x33dd6b0, SESSION_STARTED = 0x33dd888, COUNTRY_TABLE = 0x2864730, STATUS_TABLE = 0x29ccb08, STATE_TABLE = 0x29b4d58, CONTENT = 0x34f83a8, MOUNTS = 0x36917a8; }
namespace of_game { constexpr size_t STATES = 0x2c8, COUNTRIES = 0x310, LINKS = 0x340, TAGS = 0x358, HOUR = 0x468, SPEED = 0x4bc, CAMPAIGN = 0x728; }
namespace of_country { constexpr size_t ID = 8, COMMAND_POWER = 0x1f0, POLITICAL_STATUS = 0xf90; }
namespace of_state { constexpr size_t ID = 0x58, OWNER = 0xc8, CONTROLLER = 0xcc; }
namespace of_status { constexpr size_t COUNTRY = 0xc8, POLITICAL_POWER = 0xe0; }

template <class V> static void put(uint8_t *at, V value) { *(volatile V *)at = value; }
static uint8_t *room(size_t bytes) { return (uint8_t *)VirtualAlloc(nullptr, bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE); }
static void put_list(size_t field, const void *data, uint32_t count) {
    auto at = (uint8_t *)&game_world + field;
    put(at, (uint64_t)data); put(at + 8, count); put(at + 12, count);
}
static void put_text(uint8_t *at, const char *text) {
    size_t length = strlen(text);
    if (length < 16) memcpy(at, text, length + 1); else put(at, (uint64_t)text);
    put(at + 16, (uint64_t)length); put(at + 24, (uint64_t)(length < 16 ? 15 : length));
}
static void put_country(uint32_t place, uint64_t *slots, uint32_t *links) {
    uint32_t id = place + 1;
    uint8_t *country = countries + place * COUNTRY, *status = statuses + place * STATUS;
    put(country, (uint64_t)(game_image + site::COUNTRY_TABLE)); put(country + of_country::ID, id); put(country + of_country::POLITICAL_STATUS, (uint64_t)status);
    put(status, (uint64_t)(game_image + site::STATUS_TABLE)); put(status + of_status::COUNTRY, (uint64_t)country);
    slots[id] = (uint64_t)country; links[id] = id;
}

void lay_first(uint32_t place, int64_t value) { if (game_image) put(statuses + place * STATUS + of_status::POLITICAL_POWER, value); }
void lay_second(uint32_t place, int64_t value) { if (game_image) put(countries + place * COUNTRY + of_country::COMMAND_POWER, value); }
void lay_clock() {
    static const char *const campaigns[] = {"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6", "7a0c5f52-94c5-4a53-9a52-3a1b54fd9c10"};
    if (!game_image) return;
    auto state = (uint8_t *)&game_world;
    put(state + of_game::HOUR, game_world.hour); put(state + of_game::SPEED, 4); put(game_image + site::SESSION_STARTED, game_world.load_signal);
    put_text(state + of_game::CAMPAIGN, campaigns[game_world.campaign]);
}
static void put_map(uint8_t *map, const char *name, const char *descriptor, bool is_active) {
    uint8_t *head = room(0x1000), *node = head + 0x400, *content = node + 0x40;
    for (size_t link = 0; link < 24; link += 8) { put(head + link, (uint64_t)node); put(node + link, (uint64_t)head); }
    put(head + 0x19, (uint8_t)1);
    put(map, (uint64_t)head); put(map + 8, (uint64_t)1);
    put_text(content + 8, name); put_text(content + 0x48, descriptor); put(content + 0x298, (uint8_t)is_active);
}
void lay_content(bool is_there) {
    static const char *const mounts[] = {"M:/mods/a", "M:/game/dlc/dlc001/", "M:/game/", nullptr};
    static uint8_t *manager, requested[32];
    if (!manager) {
        manager = room(0x1000);
        put_text(requested, "M:/user/mod/a.mod");
        put(manager + 0x68, (uint64_t)requested); put(manager + 0x70, (uint32_t)1); put(manager + 0x74, (uint32_t)1);
        put_map(manager + 0xa0, "One", "dlc/dlc001/dlc001.dlc", true);
        put_map(manager + 0xb0, "A mod", "mod/a.mod", false);
    }
    put(game_image + site::CONTENT, is_there ? (uint64_t)manager : (uint64_t)0);
    put(game_image + site::MOUNTS, is_there ? (uint64_t)mounts : (uint64_t)0);
}
extern bool has_every_unit;
void lay_world() {
    has_every_unit = true;
    static uint64_t slots[SLOTS];
    static uint32_t links[SLOTS];
    static uint8_t tags[SLOTS][32];
    game_image = room(IMAGE); countries = room(SLOTS * COUNTRY); statuses = room(SLOTS * STATUS);
    put(game_image + site::GAME_STATE, (uint64_t)&game_world);
    for (uint32_t i = 0; i < SLOTS; i++) put_text(tags[i], ("T" + std::to_string(i)).c_str());
    for (uint32_t i = 0; i < ROWS; i++) { put_country(i, slots, links); lay_first(i, game_world.countries[i].stock); lay_second(i, game_world.countries[i].mirror); }
    for (uint32_t i = 0; i < FORTS; i++) { put_country(FIRST_FORT + i, slots, links); lay_first(FIRST_FORT + i, game_world.forts[i].level); lay_second(FIRST_FORT + i, game_world.forts[i].mirror); }
    static uint64_t states[2];
    uint8_t *state = room(0x1000);
    states[1] = (uint64_t)state;
    put(state, (uint64_t)(game_image + site::STATE_TABLE)); put(state + of_state::ID, 1); put(state + of_state::OWNER, 1); put(state + of_state::CONTROLLER, 1);
    put_list(of_game::STATES, states, 2); put_list(of_game::COUNTRIES, slots, SLOTS); put_list(of_game::LINKS, links, SLOTS); put_list(of_game::TAGS, tags, SLOTS);
    lay_content(true);
    lay_clock();
}
