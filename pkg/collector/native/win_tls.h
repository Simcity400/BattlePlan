#pragma once
#if defined(_WIN32) && !defined(__clang__)
#define WIN_TLS_PTR(type, sym) \
    static inline type *win_tls_at_##sym(void) { \
        type *p; \
        unsigned long long i; \
        __asm__("movl _tls_index(%%rip), %k1\n\tmovq %%gs:0x58, %0\n\tmovq (%0,%1,8), %0\n\tleaq " #sym "@SECREL32(%0), %0" : "=&r"(p), "=&r"(i)); \
        return p; \
    }
#define WIN_TLS_STORAGE_GLOBAL(sym, align, body) \
    __asm__(".section .tls$,\"dw\"\n.balign " #align "\n.globl " #sym "\n" #sym ":\n" body "\n.text\n");
#define WIN_TLS_STORAGE_LOCAL(sym, align, body) \
    __asm__(".section .tls$,\"dw\"\n.balign " #align "\n" #sym ":\n" body "\n.text\n");
#endif
