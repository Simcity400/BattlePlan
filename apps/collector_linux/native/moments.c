#include "linux.h"
#include <sys/mman.h>
#include <unistd.h>

static void deepest_page(u64 *low, u64 *high) {
    pthread_attr_t of;
    void *from = NULL;
    size_t bytes = 0;
    *low = *high = 0;
    if (pthread_getattr_np(pthread_self(), &of)) return;
    if (!pthread_attr_getstack(&of, &from, &bytes)) {
        u64 page = (u64)sysconf(_SC_PAGESIZE), here = (u64)__builtin_frame_address(0) & ~(page - 1);
        unsigned char is_there;
        *high = (u64)from + bytes;
        for (*low = here; *low - page >= (u64)from && !mincore((void *)(*low - page), page, &is_there) && is_there & 1;) *low -= page;
    }
    pthread_attr_destroy(&of);
}
#include "../../collector/native/moments.c"

void core_stack_seen(u32 whose) {
    u64 low, high;
    deepest_page(&low, &high);
    u64 used = high - low, most = atomic_load(&stacks[whose]);
    while (used > most && !atomic_compare_exchange_weak(&stacks[whose], &most, used)) {}
}
u64 core_stack_left(void) {
    pthread_attr_t of;
    void *from = NULL;
    size_t bytes = 0;
    if (pthread_getattr_np(pthread_self(), &of)) return 0;
    int is_known = !pthread_attr_getstack(&of, &from, &bytes);
    pthread_attr_destroy(&of);
    return is_known ? (u64)__builtin_frame_address(0) - (u64)from : 0;
}
void core_moments_anew(void) {
    atomic_store(&readings, 0);
    atomic_store(&asked_at, 0);
    atomic_store(&worst_hour, NO_HOUR);
    for (u32 i = 0; i < PARTS; i++) { atomic_store(&all[i], 0); atomic_store(&longest[i], 0); atomic_store(&worst[i], 0); }
    for (u32 i = 0; i < STACKS; i++) atomic_store(&stacks[i], 0);
    longest_shut = come = 0;
}
