#include <math.h>
#include <stdint.h>

#define POWI(name, number) \
    number name(number x, int32_t n) { \
        number result = 1; \
        for (uint32_t left = n < 0 ? -(uint32_t)n : (uint32_t)n;; x *= x) { \
            if (left & 1) result *= x; \
            if (!(left >>= 1)) return n < 0 ? 1 / result : result; \
        } \
    }
POWI(sys_powif, float)
POWI(sys_powi, double)

typedef unsigned _BitInt(192) Wide;
static Wide cubed(uint64_t x) { return (Wide)x * x * x; }

double sys_cbrt(double x) {
    double root = cbrt(x);
    if (!isfinite(x) || x == 0) return root;
    int size, scale;
    uint64_t digits = (uint64_t)ldexp(frexp(fabs(x), &size), 53);
    uint64_t rounded = (uint64_t)ldexp(frexp(fabs(root), &scale), 53);
    Wide eightfold = (Wide)digits << (size - 3 * scale + 109);
    while (cubed(2 * rounded + 1) < eightfold) rounded++;
    while (cubed(2 * rounded - 1) > eightfold) rounded--;
    return copysign(ldexp((double)rounded, scale - 53), x);
}
