/* LXc: what one value of the game costs to read on Linux, by a plain load with a fault handler of ours and by `process_vm_readv`, and
   whether a fault of the program's own still reaches the program's own handler while ours is in.

       cc -O2 -std=c17 -D_GNU_SOURCE -Wall -Wextra -Werror reads.c -o reads -lpthread && ./reads */
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <time.h>
#include <ucontext.h>
#include <unistd.h>

/* The load and the two places the handler knows: where it may fault, and where a refused one goes on. */
int read_guarded(const uint64_t *from, uint64_t *to);
extern const char read_begins[], read_ends[], read_refused[];
__asm__(".text\n.p2align 4\n.globl read_guarded\nread_guarded:\nread_begins:\n  movq (%rdi), %rax\nread_ends:\n  movq %rax, (%rsi)\n  movl $1, %eax\n  ret\nread_refused:\n  xorl %eax, %eax\n  ret\n");

static struct sigaction theirs[2];
static const int numbers[2] = {SIGSEGV, SIGBUS};
static void hand_on(int number, siginfo_t *info, void *context) {
    const struct sigaction *next = &theirs[number == SIGBUS];
    if (next->sa_flags & SA_SIGINFO) { next->sa_sigaction(number, info, context); return; }
    if (next->sa_handler == SIG_IGN && info->si_code <= 0) return;
    if (next->sa_handler == SIG_DFL || next->sa_handler == SIG_IGN) {
        struct sigaction plain = {.sa_handler = SIG_DFL};
        sigaction(number, &plain, NULL);
        if (info->si_code <= 0) raise(number);
        return;
    }
    next->sa_handler(number);
}
static void on_fault(int number, siginfo_t *info, void *context) {
    greg_t *at = &((ucontext_t *)context)->uc_mcontext.gregs[REG_RIP];
    if ((uintptr_t)*at >= (uintptr_t)read_begins && (uintptr_t)*at < (uintptr_t)read_ends) { *at = (greg_t)(uintptr_t)read_refused; return; }
    hand_on(number, info, context);
}
static void put_in(void) {
    for (int i = 0; i < 2; i++) {
        struct sigaction ours = {.sa_sigaction = on_fault};
        sigaction(numbers[i], NULL, &theirs[i]);
        ours.sa_flags = SA_SIGINFO | SA_ONSTACK | (theirs[i].sa_flags & (SA_NODEFER | SA_RESTART));
        ours.sa_mask = theirs[i].sa_mask;
        sigaction(numbers[i], &ours, NULL);
    }
}
static int take_out(void) {
    int is_ours = 1;
    for (int i = 0; i < 2; i++) {
        struct sigaction now;
        sigaction(numbers[i], NULL, &now);
        if (now.sa_sigaction != on_fault) { is_ours = 0; continue; }
        sigaction(numbers[i], &theirs[i], NULL);
    }
    return is_ours;
}

static __attribute__((noinline)) int read_by_kernel(const uint64_t *from, uint64_t *to) {
    struct iovec ours = {to, 8}, there = {(void *)(uintptr_t)from, 8};
    return process_vm_readv(getpid(), &ours, 1, &there, 1, 0) == 8;
}

static double now(void) { struct timespec t; clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return (double)t.tv_sec * 1e9 + (double)t.tv_nsec; }
enum { WORDS = 1 << 23, KERNEL = 1 << 17, FAULTS = 20000, ROUNDS = 5 };
static uint64_t next(uint64_t seed) { return seed * 6364136223846793005u + 1442695040888963407u; }
static double cost(int (*read)(const uint64_t *, uint64_t *), const uint64_t *words, uint32_t times, uint32_t among) {
    uint64_t seed = 1, value = 0, sum = 0;
    double from = now();
    for (uint32_t i = 0; i < times; i++) { seed = next(seed); if (!read(&words[(seed >> 33) % among], &value)) abort(); sum += value; }
    double took = (now() - from) / times;
    if (sum == 1) puts("");
    return took;
}

static int failed;
static volatile int *volatile nowhere = (volatile int *)24;
static void check(int ok, const char *what) { printf("%s %s\n", ok ? "PASS" : "FAIL", what); failed += !ok; }
static _Thread_local sigjmp_buf back;
static _Atomic(int) with_info, without;
static void own_with_info(int number, siginfo_t *info, void *context) { if (number == SIGSEGV && info->si_addr == (void *)24 && context) atomic_fetch_add(&with_info, 1); siglongjmp(back, 1); }
static void own_plain(int number) { if (number == SIGSEGV) atomic_fetch_add(&without, 1); siglongjmp(back, 1); }
static void fault(void) { if (!sigsetjmp(back, 1)) *nowhere = 1; }
static _Atomic(int) stop;
static void *faults_all_the_time(void *of) { int *times = of; while (!stop) { fault(); ++*times; } return NULL; }
static int dies_with(void (*handler)(int)) {
    int status = 0;
    pid_t child = fork();
    if (!child) { signal(SIGSEGV, handler); put_in(); *nowhere = 1; _exit(0); }
    waitpid(child, &status, 0);
    return WIFSIGNALED(status) ? WTERMSIG(status) : 0;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    uint64_t *words = mmap(NULL, WORDS * 8ull, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), value;
    for (uint32_t i = 0; i < WORDS; i++) words[i] = i;
    const uint64_t *closed = mmap(NULL, 4096, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    put_in();
    for (int round = 0; round < ROUNDS; round++) {
        double near = cost(read_guarded, words, WORDS, 4096), far = cost(read_guarded, words, WORDS, WORDS);
        double near_kernel = cost(read_by_kernel, words, KERNEL, 4096), far_kernel = cost(read_by_kernel, words, KERNEL, WORDS);
        double from = now();
        for (int i = 0; i < FAULTS; i++) if (read_guarded(closed, &value)) abort();
        double refused = (now() - from) / FAULTS;
        from = now();
        for (int i = 0; i < FAULTS; i++) { take_out(); put_in(); }
        double swapped = (now() - from) / FAULTS;
        printf("COST ns a value: load %.1f, over 64 MB %.1f; process_vm_readv %.0f, over 64 MB %.0f; a refused load %.0f; the handler in and out %.0f\n", near, far, near_kernel, far_kernel, refused, swapped);
    }
    check(!read_guarded(closed, &value) && !read_guarded((const uint64_t *)8, &value) && read_guarded(words + 5, &value) && value == 5, "a page that is closed and an address that never was are refused, and the next value is right");
    check(!read_guarded((const uint64_t *)0x8000000000000000u, &value), "so is an address that no processor takes, which comes without its number");
    take_out();

    struct sigaction own = {.sa_sigaction = own_with_info, .sa_flags = SA_SIGINFO}, found;
    sigaction(SIGSEGV, &own, NULL);
    put_in();
    pthread_t thread;
    int times = 0;
    pthread_create(&thread, NULL, faults_all_the_time, &times);
    int refused = 0, turns = 0;
    for (int i = 0; i < 3000; i++) { take_out(); put_in(); for (int k = 0; k < 20; k++) refused += !read_guarded(closed, &value); turns += 20; }
    stop = 1;
    pthread_join(thread, NULL);
    check(times > 100 && with_info == times && refused == turns, "a thread of the program that faults all the time gets each fault with address and registers, while we read, and come and go");
    check(take_out(), "the handler in place is still ours");
    sigaction(SIGSEGV, NULL, &found);
    check(found.sa_sigaction == own_with_info && found.sa_flags & SA_SIGINFO, "behind us the program has its own handler back");
    signal(SIGSEGV, own_plain);
    put_in();
    fault();
    check(without == 1, "a handler of the old kind gets it too");
    signal(SIGSEGV, own_plain);
    check(!take_out(), "one that the program puts in meanwhile is seen, and left alone");
    fault();
    check(without == 2, "and works");
    signal(SIGSEGV, SIG_DFL);
    check(dies_with(SIG_DFL) == SIGSEGV && dies_with(SIG_IGN) == SIGSEGV, "a program without a handler dies of its own fault as it did, by the same signal");
    puts("END of the reads");
    return failed != 0;
}
