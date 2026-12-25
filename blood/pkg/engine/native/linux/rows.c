#include <stddef.h>
#include <stdint.h>

int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length);

typedef struct { uint64_t from, length; } Part;

uint64_t engine_copy_rows(const uint64_t *objects, size_t count, const Part *parts, size_t part_count, uint64_t stride, uint8_t *to) {
    for (size_t i = 0; i < count; i++, to += stride) {
        uint8_t *at = to;
        for (size_t p = 0; p < part_count; p++) {
            if (!sys_read_bytes(objects[i] + parts[p].from, at, parts[p].length)) return i;
            at += parts[p].length;
        }
    }
    return count;
}

typedef struct { uint64_t address; uint32_t start, length; } Span;

uint64_t engine_copy_spans(const Span *spans, size_t count, uint8_t *to, size_t room) {
    for (size_t i = 0; i < count; i++) {
        if (spans[i].start > room || spans[i].length > room - spans[i].start) return i;
        if (!sys_read_bytes(spans[i].address, to + spans[i].start, spans[i].length)) return i;
    }
    return count;
}

void engine_hint(uint64_t address, uint64_t length) {
    for (uint64_t at = 0; at < length && at < 1024; at += 64) __builtin_prefetch((const void *)(uintptr_t)(address + at));
}
