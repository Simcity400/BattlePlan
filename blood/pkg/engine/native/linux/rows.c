#define _GNU_SOURCE
#include <stddef.h>
#include <stdint.h>
#include <sys/uio.h>
#include <unistd.h>

typedef struct { uint64_t from, length; } Part;

uint64_t engine_copy_rows(const uint64_t *objects, size_t count, const Part *parts, size_t part_count, uint64_t stride, uint8_t *to) {
    for (size_t i = 0; i < count; i++, to += stride) {
        uint8_t *at = to;
        for (size_t p = 0; p < part_count; p++) {
            struct iovec ours = {at, parts[p].length}, theirs = {(void *)(uintptr_t)(objects[i] + parts[p].from), parts[p].length};
            if (process_vm_readv(getpid(), &ours, 1, &theirs, 1, 0) != (ssize_t)parts[p].length) return i;
            at += parts[p].length;
        }
    }
    return count;
}

typedef struct { uint64_t address; uint32_t start, length; } Span;

uint64_t engine_copy_spans(const Span *spans, size_t count, uint8_t *to, size_t room) {
    for (size_t i = 0; i < count; i++) {
        if (spans[i].start > room || spans[i].length > room - spans[i].start) return i;
        struct iovec ours = {to + spans[i].start, spans[i].length}, theirs = {(void *)(uintptr_t)spans[i].address, spans[i].length};
        if (process_vm_readv(getpid(), &ours, 1, &theirs, 1, 0) != (ssize_t)spans[i].length) return i;
    }
    return count;
}

void engine_hint(uint64_t address, uint64_t length) {
    for (uint64_t at = 0; at < length && at < 1024; at += 64) __builtin_prefetch((const void *)(uintptr_t)(address + at));
}
