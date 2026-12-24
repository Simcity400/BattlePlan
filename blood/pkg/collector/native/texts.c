#include "pages.h"
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>

#define ONE (1ull << 40)
#define FILLED(state) ((state) & (ONE - 1))
typedef struct Page {
    struct Page *next;
    uint64_t size;
    _Alignas(64) _Atomic(uint64_t) state;
    uint8_t bytes[];
} Page;
enum { PAGE = 65536 - sizeof(Page) };
typedef struct Text { Page *page; uint64_t length; uint8_t bytes[]; } Text;

static _Atomic(Page *) newest, all;

static Page *add_page(uint64_t size) {
    Page *page = pages_take(sizeof *page + size);
    if (!page) return NULL;
    page->size = size;
    page->next = atomic_load(&all);
    while (!atomic_compare_exchange_weak(&all, &page->next, page)) {}
    return page;
}

static Page *empty_page(const Page *full, uint64_t need) {
    for (Page *page = atomic_load(&all); page; page = page->next) {
        uint64_t state = atomic_load(&page->state);
        if (page == full || page->size < need || state >= ONE) continue;
        if (!state || atomic_compare_exchange_strong(&page->state, &state, 0)) return page;
    }
    return NULL;
}

static void copy(uint8_t *to, const uint8_t *from, size_t length) {
    for (; length >= 16; to += 16, from += 16, length -= 16) memcpy(to, from, 16);
    if (length & 8) { memcpy(to, from, 8); to += 8; from += 8; }
    for (length &= 7; length; length--) *to++ = *from++;
}

uint64_t texts_keep(const uint8_t *bytes, size_t length) {
    uint64_t need = (sizeof(Text) + length + 15) & ~(uint64_t)15;
    for (;;) {
        Page *page = atomic_load_explicit(&newest, memory_order_acquire);
        if (page) {
            uint64_t at = FILLED(atomic_fetch_add(&page->state, need + ONE));
            if (at <= page->size && need <= page->size - at) {
                Text *text = (Text *)(page->bytes + at);
                text->page = page;
                text->length = length;
                if (length <= 512) copy(text->bytes, bytes, length); else memcpy(text->bytes, bytes, length);
                return (uint64_t)(uintptr_t)text;
            }
            atomic_fetch_sub(&page->state, ONE);
        }
        Page *next = empty_page(page, need);
        if (!next) next = add_page(need > PAGE ? need : PAGE);
        if (!next) return 0;
        atomic_compare_exchange_strong(&newest, &page, next);
    }
}
uint64_t texts_length(uint64_t text) { return ((const Text *)(uintptr_t)text)->length; }
void texts_read(uint64_t text, uint8_t *out, size_t length) { memcpy(out, ((const Text *)(uintptr_t)text)->bytes, length); }
void texts_let_go(uint64_t text) { atomic_fetch_sub(&((Text *)(uintptr_t)text)->page->state, ONE); }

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
