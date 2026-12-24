#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

extern void *calloc(size_t count, size_t size);

enum { PAGE = 65536 };
#define TIMES (1ull << 40)
typedef struct Page {
    struct Page *next;
    uint64_t size;
    _Atomic(uint64_t) used, live;
    uint8_t bytes[];
} Page;
typedef struct Text { Page *page; uint64_t length; uint8_t bytes[]; } Text;

static _Atomic(Page *) newest, all;

static Page *add_page(uint64_t size) {
    Page *page = calloc(1, sizeof *page + size);
    if (!page) return NULL;
    page->size = size;
    page->next = atomic_load(&all);
    while (!atomic_compare_exchange_weak(&all, &page->next, page)) {}
    return page;
}

static Page *empty_page(const Page *full, uint64_t need) {
    for (Page *page = atomic_load(&all); page; page = page->next) {
        uint64_t used = atomic_load(&page->used);
        if (page == full || page->size < need || atomic_load(&page->live)) continue;
        if (!(used % TIMES) || atomic_compare_exchange_strong(&page->used, &used, (used / TIMES + 1) * TIMES)) return page;
    }
    return NULL;
}

uint64_t texts_keep(const uint8_t *bytes, size_t length) {
    uint64_t need = (sizeof(Text) + length + 15) & ~(uint64_t)15;
    for (;;) {
        Page *page = atomic_load(&newest);
        if (page) {
            atomic_fetch_add(&page->live, 1);
            uint64_t at = atomic_fetch_add(&page->used, need) % TIMES;
            if (at <= page->size && need <= page->size - at) {
                Text *text = (Text *)(page->bytes + at);
                text->page = page;
                text->length = length;
                memcpy(text->bytes, bytes, length);
                return (uint64_t)(uintptr_t)text;
            }
            atomic_fetch_sub(&page->live, 1);
        }
        Page *next = empty_page(page, need);
        if (!next) next = add_page(need > PAGE ? need : PAGE);
        if (!next) return 0;
        atomic_compare_exchange_strong(&newest, &page, next);
    }
}
uint64_t texts_length(uint64_t text) { return ((const Text *)(uintptr_t)text)->length; }
void texts_read(uint64_t text, uint8_t *out, size_t length) { memcpy(out, ((const Text *)(uintptr_t)text)->bytes, length); }
void texts_let_go(uint64_t text) { atomic_fetch_sub(&((Text *)(uintptr_t)text)->page->live, 1); }

uint32_t texts_prepare(void) {
    Page *page = atomic_load(&newest);
    if (!page) {
        Page *first = add_page(PAGE);
        if (!first) return 0;
        atomic_compare_exchange_strong(&newest, &page, first);
        page = atomic_load(&newest);
    }
    return empty_page(page, PAGE) || add_page(PAGE);
}
