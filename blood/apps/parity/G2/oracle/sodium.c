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

int sodium_runtime_has_ssse3(void) { return 0; }
int sodium_runtime_has_sse41(void) { return 0; }
int sodium_runtime_has_avx2(void) { return 0; }
int blake2b_compress_ssse3(void) { abort(); }
int blake2b_compress_sse41(void) { abort(); }
int blake2b_compress_avx2(void) { abort(); }

#include <stdio.h>
#include <string.h>

#include "crypto_generichash_blake2b.h"
#include "crypto_hash_sha256.h"
#include "crypto_sign_ed25519.h"

static int digit(int c) { return c >= 'a' ? c - 'a' + 10 : c - '0'; }

static size_t unhex(char **at, unsigned char *out) {
    size_t length = 0;
    for (; **at > ' '; *at += 2) out[length++] = (unsigned char) (digit((*at)[0]) * 16 + digit((*at)[1]));
    if (**at == ' ') ++*at;
    return length;
}

static void hex(const unsigned char *bytes, size_t length, FILE *to) {
    for (size_t i = 0; i < length; i++) fprintf(to, "%02x", bytes[i]);
}

int main(int count, char **words) {
    if (count != 3) return 2;
    FILE *from = fopen(words[1], "rb"), *to = fopen(words[2], "wb");
    if (!from || !to) return 1;
    fseek(from, 0, SEEK_END);
    size_t length = (size_t) ftell(from);
    rewind(from);
    char *text = calloc(length + 1, 1), *at = text;
    unsigned char *message = malloc(length + 1), key[32], signature[64], long_hash[64], short_hash[32];
    if (!text || !message || fread(text, 1, length, from) != length) return 1;
    while (*at) {
        while (*at != ' ') at++;
        at++;
        if (unhex(&at, key) != 32 || unhex(&at, signature) != 64) return 1;
        size_t bytes = unhex(&at, message);
        while (*at == '\r' || *at == '\n') at++;
        int valid = crypto_sign_ed25519_verify_detached(signature, message, bytes, key) == 0;
        crypto_generichash_blake2b(long_hash, 64, message, bytes, NULL, 0);
        crypto_hash_sha256(short_hash, message, bytes);
        fprintf(to, "%s ", valid ? "valid" : "invalid");
        hex(long_hash, 64, to);
        fputc(' ', to);
        hex(short_hash, 32, to);
        fputc('\n', to);
    }
    return fclose(to) != 0;
}
