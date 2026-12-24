#define _GNU_SOURCE
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <unistd.h>

static int32_t copy(void *to, uint64_t from, size_t length) {
    struct iovec ours = {to, length}, theirs = {(void *)(uintptr_t)from, length};
    return process_vm_readv(getpid(), &ours, 1, &theirs, 1, 0) == (ssize_t)length;
}

#define WORD(bits) \
    int32_t sys_read_##bits(uint64_t from, uint64_t *to) { \
        uint##bits##_t word; \
        if (!copy(&word, from, sizeof word)) return 0; \
        *to = word; \
        return 1; \
    }
WORD(8)
WORD(16)
WORD(32)
WORD(64)

int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length) { return copy(to, from, length); }

uint64_t sys_test_page(uint32_t kind) {
    uint8_t *page = mmap(NULL, 8192, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 0;
    if (kind == 1) {
        if (mprotect(page, 4096, PROT_READ | PROT_WRITE)) return 0;
        memset(page, 1, 4096);
    }
    return (uint64_t)(uintptr_t)page;
}
