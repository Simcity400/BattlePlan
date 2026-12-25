#define _GNU_SOURCE
#include <signal.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <ucontext.h>
#include <unistd.h>

static int32_t copy(void *to, uint64_t from, size_t length) {
    struct iovec ours = {to, length}, theirs = {(void *)(uintptr_t)from, length};
    return process_vm_readv(getpid(), &ours, 1, &theirs, 1, 0) == (ssize_t)length;
}

int32_t sys_load_8(uint64_t from, uint64_t *to), sys_load_16(uint64_t from, uint64_t *to), sys_load_32(uint64_t from, uint64_t *to), sys_load_64(uint64_t from, uint64_t *to), sys_load_bytes(uint64_t from, uint8_t *to, size_t length);
extern const char sys_loads_begin[], sys_loads_end[], sys_load_refused[];
#define OF_LOADS(name) ".globl " name "\n.hidden " name "\n" name ":\n"
__asm__(
    ".pushsection .text\n.p2align 4\n"
    OF_LOADS("sys_loads_begin")
    OF_LOADS("sys_load_8") "movzbl (%rdi), %eax\njmp 1f\n"
    OF_LOADS("sys_load_16") "movzwl (%rdi), %eax\njmp 1f\n"
    OF_LOADS("sys_load_32") "movl (%rdi), %eax\njmp 1f\n"
    OF_LOADS("sys_load_64") "movq (%rdi), %rax\n"
    "1: movq %rax, (%rsi)\nmovl $1, %eax\nret\n"
    OF_LOADS("sys_load_bytes")
    "2: cmpq $16, %rdx\njb 3f\nmovdqu (%rdi), %xmm0\nmovdqu %xmm0, (%rsi)\naddq $16, %rdi\naddq $16, %rsi\nsubq $16, %rdx\njmp 2b\n"
    "3: testb $8, %dl\njz 4f\nmovq (%rdi), %rax\nmovq %rax, (%rsi)\naddq $8, %rdi\naddq $8, %rsi\n"
    "4: andl $7, %edx\njz 6f\n"
    "5: movzbl (%rdi), %eax\nmovb %al, (%rsi)\nincq %rdi\nincq %rsi\ndecl %edx\njnz 5b\n"
    "6: movl $1, %eax\nret\n"
    OF_LOADS("sys_loads_end")
    OF_LOADS("sys_load_refused") "xorl %eax, %eax\nret\n"
    ".popsection\n");

static _Thread_local uint32_t is_caught;
uint32_t sys_reads_are_caught(uint32_t yes) {
    uint32_t before = is_caught;
    is_caught = yes;
    return before;
}

static struct sigaction theirs[2], first[2];
static uint32_t has_first[2];
static const int faults[2] = {SIGSEGV, SIGBUS};
static void falls_through(int number, const siginfo_t *info) {
    struct sigaction plain = {.sa_handler = SIG_DFL};
    sigaction(number, &plain, NULL);
    if (info->si_code <= 0) raise(number);
}
#define KEEPS_OUR_FRAME __asm__ volatile("")
static void hand_on(int number, siginfo_t *info, void *context, int by_the_kernel) {
    struct sigaction next = by_the_kernel ? theirs[number == SIGBUS] : first[number == SIGBUS];
    if (next.sa_handler == SIG_DFL) { falls_through(number, info); return; }
    if (next.sa_handler == SIG_IGN) { if (info->si_code > 0) falls_through(number, info); return; }
    if (next.sa_flags & SA_SIGINFO) next.sa_sigaction(number, info, context); else next.sa_handler(number);
    KEEPS_OUR_FRAME;
}
static void on_fault(int number, siginfo_t *info, void *context) {
    enum { WAY_BACK_AND_FRAME = 16 };
    int by_the_kernel = (uintptr_t)__builtin_frame_address(0) + WAY_BACK_AND_FRAME == (uintptr_t)context;
    greg_t *at = &((ucontext_t *)context)->uc_mcontext.gregs[REG_RIP];
    uintptr_t from = (uintptr_t)*at;
    if (from >= (uintptr_t)sys_loads_begin && from < (uintptr_t)sys_loads_end) *at = (greg_t)(uintptr_t)sys_load_refused;
    else hand_on(number, info, context, by_the_kernel);
}
uint32_t sys_catch_begin(void) {
    for (int i = 0; i < 2; i++) {
        struct sigaction ours = {.sa_sigaction = on_fault}, before;
        if (sigaction(faults[i], NULL, &before)) return 0;
        if (before.sa_flags & SA_SIGINFO && before.sa_sigaction == on_fault) continue;
        theirs[i] = before;
        if (!has_first[i]) { first[i] = before; has_first[i] = 1; }
        ours.sa_flags = SA_SIGINFO | SA_ONSTACK | (before.sa_flags & (SA_NODEFER | SA_RESTART));
        ours.sa_mask = before.sa_mask;
        if (sigaction(faults[i], &ours, NULL)) return 0;
    }
    return 1;
}
void sys_catch_end(void) {
    for (int i = 0; i < 2; i++) {
        struct sigaction now;
        if (!sigaction(faults[i], NULL, &now) && now.sa_flags & SA_SIGINFO && now.sa_sigaction == on_fault) sigaction(faults[i], &theirs[i], NULL);
    }
}

#define WORD(bits) \
    int32_t sys_read_##bits(uint64_t from, uint64_t *to) { \
        uint##bits##_t word; \
        if (is_caught) return sys_load_##bits(from, to); \
        if (!copy(&word, from, sizeof word)) return 0; \
        *to = word; \
        return 1; \
    }
WORD(8)
WORD(16)
WORD(32)
WORD(64)

int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length) { return is_caught ? sys_load_bytes(from, to, length) : copy(to, from, length); }

uint64_t sys_test_page(uint32_t kind) {
    uint8_t *page = mmap(NULL, 8192, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 0;
    if (kind == 1) {
        if (mprotect(page, 4096, PROT_READ | PROT_WRITE)) return 0;
        memset(page, 1, 4096);
    }
    return (uint64_t)(uintptr_t)page;
}
