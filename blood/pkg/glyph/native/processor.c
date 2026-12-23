// Which way vello takes on this processor: with the instructions of x86-64-v3, among them the one that multiplies and adds in
// one step, or without. The list is that of `Level::new` in fearless_simd 0.4.1.
#include <cpuid.h>
#include <stdint.h>

#define HAS(word, bit) (((word) >> (bit)) & 1u)

int32_t glyph_processor_fuses(void) {
    unsigned a, b, c, d;
    if (!__get_cpuid(1, &a, &b, &c, &d)) return 0;
    // fma, cmpxchg16b, movbe, popcnt, xsave, its use by the system, avx, f16c
    if (!(HAS(c, 12) && HAS(c, 13) && HAS(c, 22) && HAS(c, 23) && HAS(c, 26) && HAS(c, 27) && HAS(c, 28) && HAS(c, 29))) return 0;
    unsigned low, high;
    __asm__ volatile("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    if ((low & 6u) != 6u) return 0; // the system does not keep the wide registers
    if (!__get_cpuid_count(7, 0, &a, &b, &c, &d)) return 0;
    if (!(HAS(b, 3) && HAS(b, 5) && HAS(b, 8))) return 0; // bmi1, avx2, bmi2
    if (!__get_cpuid(0x80000001u, &a, &b, &c, &d)) return 0;
    return (int32_t)HAS(c, 5); // lzcnt
}
