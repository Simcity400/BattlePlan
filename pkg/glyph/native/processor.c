#include <cpuid.h>
#include <stdint.h>

#define HAS(word, bit) (((word) >> (bit)) & 1u)

__attribute__((externally_visible)) int32_t glyph_processor_fuses(void) {
    unsigned a, b, c, d;
    if (!__get_cpuid(1, &a, &b, &c, &d)) return 0;
    if (!(HAS(c, 12) && HAS(c, 13) && HAS(c, 22) && HAS(c, 23) && HAS(c, 26) && HAS(c, 27) && HAS(c, 28) && HAS(c, 29))) return 0;
    unsigned low, high;
    __asm__ volatile("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    if ((low & 6u) != 6u) return 0;
    if (!__get_cpuid_count(7, 0, &a, &b, &c, &d)) return 0;
    if (!(HAS(b, 3) && HAS(b, 5) && HAS(b, 8))) return 0;
    if (!__get_cpuid(0x80000001u, &a, &b, &c, &d)) return 0;
    return (int32_t)HAS(c, 5);
}
