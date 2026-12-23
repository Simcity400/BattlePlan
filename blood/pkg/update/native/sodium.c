// What the files of libsodium that check a signature need of its sodium/utils.c, sodium/core.c and sodium/runtime.c.
#include <stddef.h>
#include <stdlib.h>

#include "core.h"
#include "utils.h"

void sodium_misuse(void) { abort(); }

void sodium_memzero(void *const at, const size_t length) {
    volatile unsigned char *volatile bytes = (volatile unsigned char *volatile) at;
    for (size_t i = 0; i < length; i++) bytes[i] = 0;
}

int sodium_memcmp(const void *const one, const void *const other, size_t length) {
    const volatile unsigned char *volatile a = (const volatile unsigned char *volatile) one;
    const volatile unsigned char *volatile b = (const volatile unsigned char *volatile) other;
    volatile unsigned char differs = 0;
    for (size_t i = 0; i < length; i++) differs |= a[i] ^ b[i];
    return (1 & ((differs - 1) >> 8)) - 1;
}

int sodium_is_zero(const unsigned char *n, const size_t length) {
    volatile unsigned char any = 0;
    for (size_t i = 0; i < length; i++) any |= n[i];
    return 1 & ((any - 1) >> 8);
}

// BLAKE2b runs as plain C, which it does by itself as long as nobody asks for the best way of this processor. Nobody does; the
// names only have to be there.
int sodium_runtime_has_ssse3(void) { return 0; }
int sodium_runtime_has_sse41(void) { return 0; }
int sodium_runtime_has_avx2(void) { return 0; }
int blake2b_compress_ssse3(void) { abort(); }
int blake2b_compress_sse41(void) { abort(); }
int blake2b_compress_avx2(void) { abort(); }
