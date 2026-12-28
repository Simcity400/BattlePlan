#pragma once
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <stddef.h>

#ifdef _WIN32
__declspec(dllimport) void *__stdcall VirtualAlloc(void *at, size_t size, unsigned long type, unsigned long protect);
__declspec(dllimport) int __stdcall VirtualFree(void *at, size_t size, unsigned long type);
static inline void *pages_take(size_t size) { return VirtualAlloc(NULL, size, 0x3000, 4); }
static inline void pages_give(void *pages, size_t size) { (void)size; VirtualFree(pages, 0, 0x8000); }
#else
#include <sys/mman.h>
static inline void *pages_take(size_t size) {
    void *pages = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    return pages == MAP_FAILED ? NULL : pages;
}
static inline void pages_give(void *pages, size_t size) { munmap(pages, size); }
#endif
