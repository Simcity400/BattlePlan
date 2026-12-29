#define _GNU_SOURCE
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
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

// An hour owns both dispositions, or neither. Only begin/end take the lock. A
// fault may interrupt either of them and a game's handler may siglongjmp away.
static pthread_mutex_t changing = PTHREAD_MUTEX_INITIALIZER;
static unsigned readers;
static _Atomic int guarded;
static const int faults[] = {SIGSEGV, SIGBUS};
static struct sigaction saved[2];
static int installed, chained;
typedef void (*Handler)(int);
static _Atomic(Handler) previous[2];
// Whom the previous one replaced. A handler that asked for ours during an hour
// and was set behind it calls us back: the report then goes on to this one.
static _Atomic(Handler) older[2];

static int ours(const struct sigaction *action);
static void dispatch(int number, siginfo_t *info, void *context, int with_info) {
    greg_t *at = &((ucontext_t *)context)->uc_mcontext.gregs[REG_RIP];
    uintptr_t from = (uintptr_t)*at;
    if (info->si_code > 0 && from >= (uintptr_t)sys_loads_begin && from < (uintptr_t)sys_loads_end) {
        *at = (greg_t)(uintptr_t)sys_load_refused;
        // A handler set above ours within the hour has just heard a fault of
        // ours, and a crash reporter would tell it. From here on it hears none.
        struct sigaction now;
        if (sigaction(number, NULL, &now) || !ours(&now)) atomic_store(&guarded, 0);
        return;
    }
    // One fault has one context all the way down the chain. Behind a handler
    // that jumped out, the next fault begins no deeper than the last one did.
    static _Thread_local void *told, *from_here;
    void *here = __builtin_frame_address(0);
    int is_back = context == told && here < from_here;
    if (!is_back) { told = context; from_here = here; }
    struct sigaction next = {.sa_handler = atomic_load(&(is_back ? older : previous)[number == SIGBUS])};
    if (next.sa_handler == SIG_IGN && info->si_code <= 0) return;
    if (next.sa_handler == SIG_DFL || next.sa_handler == SIG_IGN) {
        struct sigaction plain = {.sa_handler = SIG_DFL};
        sigaction(number, &plain, NULL);
        if (info->si_code <= 0) raise(number);
        return;
    }
    if (with_info) next.sa_sigaction(number, info, context);
    else next.sa_handler(number);
    // Not a jump: our frame has to stand while the others run, or a call back
    // could not be told from the next fault.
    __asm__ volatile("");
}
static void on_fault(int number, siginfo_t *info, void *context) { dispatch(number, info, context, 1); }
static void on_plain(int number, siginfo_t *info, void *context) { dispatch(number, info, context, 0); }

static int ours(const struct sigaction *action) {
    return (action->sa_flags & SA_SIGINFO) && (action->sa_sigaction == on_fault || action->sa_sigaction == on_plain);
}
static void restore(void) {
    atomic_store(&guarded, 0);
    while (installed) {
        int slot = --installed, number = faults[slot];
        struct sigaction now;
        if (sigaction(number, NULL, &now) || !ours(&now)) {
            // A later handler can keep and call our address indefinitely. Leave
            // its predecessor intact and never form a cycle by wrapping it.
            chained = 1;
        } else if (sigaction(number, &saved[slot], &now)) {
            chained = 1;
        } else if (!ours(&now)) {
            sigaction(number, &now, NULL);
            chained = 1;
        }
    }
}
static int install(void) {
    if (chained) return 1;
    for (int slot = 0; slot < 2; slot++) {
        int number = faults[slot];
        struct sigaction before;
        if (sigaction(number, NULL, &before)) {
            restore();
            return 0;
        }
        // A one-shot action must be consumed by the kernel, even if it jumps
        // out or reinstalls itself. Use process_vm_readv for this hour.
        if ((before.sa_flags & SA_RESETHAND) || ours(&before)) {
            restore();
            return 1;
        }
        struct sigaction action = {
            .sa_sigaction = before.sa_flags & SA_SIGINFO ? on_fault : on_plain,
            .sa_flags = SA_SIGINFO | (before.sa_flags & (SA_ONSTACK | SA_NODEFER | SA_RESTART)),
            .sa_mask = before.sa_mask
        };
        Handler last = atomic_load(&previous[slot]);
        if (last != before.sa_handler) atomic_store(&older[slot], last);
        atomic_store(&previous[slot], before.sa_handler);
        if (sigaction(number, &action, &saved[slot])) {
            restore();
            return 0;
        }
        installed++;
        if (saved[slot].sa_handler != before.sa_handler || saved[slot].sa_flags != before.sa_flags ||
            memcmp(&saved[slot].sa_mask, &before.sa_mask, _NSIG / 8)) {
            restore();
            return 1;
        }
    }
    atomic_store(&guarded, 1);
    return 1;
}
uint32_t sys_catch_begin(void) {
    pthread_mutex_lock(&changing);
    int ok = readers || install();
    if (ok) readers++;
    pthread_mutex_unlock(&changing);
    return ok;
}
void sys_catch_end(void) {
    pthread_mutex_lock(&changing);
    if (readers && !--readers) restore();
    pthread_mutex_unlock(&changing);
}
void sys_catch_in_child(void) {
    // The service threads and the holder of changing did not survive fork.
    is_caught = 0;
    readers = 0;
    changing = (pthread_mutex_t)PTHREAD_MUTEX_INITIALIZER;
    restore();
}
static int direct(void) { return is_caught && atomic_load_explicit(&guarded, memory_order_relaxed); }

#define WORD(bits) \
    int32_t sys_read_##bits(uint64_t from, uint64_t *to) { \
        uint##bits##_t word; \
        if (direct()) return sys_load_##bits(from, to); \
        if (!copy(&word, from, sizeof word)) return 0; \
        *to = word; \
        return 1; \
    }
WORD(8)
WORD(16)
WORD(32)
WORD(64)

int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length) { return direct() ? sys_load_bytes(from, to, length) : copy(to, from, length); }

uint64_t sys_test_page(uint32_t kind) {
    uint8_t *page = mmap(NULL, 8192, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 0;
    if (kind == 1) {
        if (mprotect(page, 4096, PROT_READ | PROT_WRITE)) return 0;
        memset(page, 1, 4096);
    }
    return (uint64_t)(uintptr_t)page;
}
