#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct Event { uint64_t number; uint32_t hook, thread; uint64_t fields[6], world; } Event;

enum { ROOM = 65536 };
static Event told[ROOM];
static uint64_t count, passed[17];

void core_explain(uint32_t cause, const uint8_t *text, size_t length) {
    fprintf(stderr, "a callback refused (%u): %.*s\n", cause, (int)length, (const char *)text);
    exit(3);
}
void core_event(Event *event) {
    if (count == ROOM) { fprintf(stderr, "too many events in one step\n"); exit(3); }
    event->number = count + 1;
    event->world = 1;
    told[count++] = *event;
}
uint64_t core_passed(uint32_t which) { return which < 17 ? passed[which] : 0; }
uint32_t core_has_stopped(void) { return 0; }
uint32_t core_reading_now(void) { return 0; }
void core_wait_until_read(uint32_t closing) { (void)closing; }

void k4_pass(uint32_t which, uint64_t value) { passed[which] = value; }
uint64_t k4_take(Event *out, size_t room) {
    uint64_t taken = count < room ? count : room;
    memcpy(out, told, taken * sizeof *out);
    count = 0;
    return taken;
}
