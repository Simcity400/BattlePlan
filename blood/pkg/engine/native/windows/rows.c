#include <emmintrin.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>

#define ALONE static __declspec(noinline)
enum { AHEAD = 16, LINES = 32, LINE = 64 };

typedef struct { uint64_t from, length; } Part;

typedef struct {
    const uint64_t *objects;
    size_t count;
    const Part *parts;
    size_t part_count;
    uint64_t stride;
    uint8_t *to;
    volatile size_t whole;
} Rows;

/* The cache lines of one object that its parts touch. */
static size_t lines_of(const Rows *rows, uint64_t *lines) {
    size_t count = 0;
    for (size_t i = 0; i < rows->part_count; i++) {
        uint64_t last = rows->parts[i].from + rows->parts[i].length - 1;
        for (uint64_t at = rows->parts[i].from;; at = at + LINE < last ? at + LINE : last) {
            size_t seen = 0;
            while (seen < count && lines[seen] / LINE != at / LINE) seen++;
            if (seen == count) {
                if (count == LINES) return count;
                lines[count++] = at;
            }
            if (at == last) break;
        }
    }
    return count;
}

static inline void hint(uint64_t object, const uint64_t *lines, size_t count) {
    for (size_t i = 0; i < count; i++) _mm_prefetch((const char *)(uintptr_t)(object + lines[i]), _MM_HINT_T0);
}

static inline void copy(uint8_t *to, const uint8_t *from, uint64_t length) {
    switch (length) {
        case 1: *to = *(const volatile uint8_t *)from; break;
        case 2: memcpy(to, from, 2); break;
        case 4: memcpy(to, from, 4); break;
        case 8: memcpy(to, from, 8); break;
        case 16: memcpy(to, from, 16); break;
        default: memcpy(to, from, length); break;
    }
}

ALONE void copy_rows(Rows *rows) {
    uint64_t lines[LINES];
    size_t line_count = lines_of(rows, lines);
    for (size_t i = 0; i < rows->count && i < AHEAD; i++) hint(rows->objects[i], lines, line_count);
    uint8_t *to = rows->to;
    for (size_t i = 0; i < rows->count; i++, to += rows->stride) {
        if (i + AHEAD < rows->count) hint(rows->objects[i + AHEAD], lines, line_count);
        uint8_t *at = to;
        for (size_t p = 0; p < rows->part_count; p++) {
            copy(at, (const uint8_t *)(uintptr_t)(rows->objects[i] + rows->parts[p].from), rows->parts[p].length);
            at += rows->parts[p].length;
        }
        rows->whole = i + 1;
    }
}

static void guard_again(uint64_t at) {
    MEMORY_BASIC_INFORMATION page;
    if (VirtualQuery((const void *)(uintptr_t)at, &page, sizeof page) && page.State == MEM_COMMIT && !(page.Protect & PAGE_GUARD)) {
        DWORD before;
        VirtualProtect((void *)(uintptr_t)at, 1, page.Protect | PAGE_GUARD, &before);
    }
}

/* Only a fault in the row that was being copied is a refusal. Anything else is a mistake of ours. */
static int refused(const EXCEPTION_RECORD *fault, const Rows *rows) {
    DWORD code = fault->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION && code != EXCEPTION_IN_PAGE_ERROR) return EXCEPTION_CONTINUE_SEARCH;
    if (fault->NumberParameters < 2 || rows->whole >= rows->count) return EXCEPTION_CONTINUE_SEARCH;
    uint64_t at = fault->ExceptionInformation[1], object = rows->objects[rows->whole];
    int ours = at == UINT64_MAX;
    for (size_t p = 0; p < rows->part_count && !ours; p++) ours = at - (object + rows->parts[p].from) < rows->parts[p].length;
    if (!ours) return EXCEPTION_CONTINUE_SEARCH;
    if (code == STATUS_GUARD_PAGE_VIOLATION) guard_again(at);
    return EXCEPTION_EXECUTE_HANDLER;
}

uint64_t engine_copy_rows(const uint64_t *objects, size_t count, const Part *parts, size_t part_count, uint64_t stride, uint8_t *to) {
    Rows rows = {objects, count, parts, part_count, stride, to, 0};
    __try { copy_rows(&rows); }
    __except (refused(GetExceptionInformation()->ExceptionRecord, &rows)) { }
    return rows.whole;
}

void engine_hint(uint64_t address, uint64_t length) {
    if (length == 0) return;
    uint64_t last = length - 1;
    for (uint64_t at = 0, lines = 0; lines < AHEAD; lines++) {
        _mm_prefetch((const char *)(uintptr_t)(address + at), _MM_HINT_T0);
        if (at >= last) return;
        at = last - at > LINE ? at + LINE : last;
    }
    _mm_prefetch((const char *)(uintptr_t)(address + last), _MM_HINT_T0);
}
