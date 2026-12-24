/* A C program that knows nothing of the library: threads of its own, handlers of its own, faults of its own, children. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

static int (*point)(uint64_t);
static int (*breaks)(char *, size_t);
static uint32_t (*calls)(uint64_t *);
static int failed;
static volatile int *volatile nowhere = (volatile int *)16;
static void check(int ok, const char *what) { printf("%s %s\n", ok ? "PASS" : "FAIL", what); failed += !ok; }

static _Thread_local sigjmp_buf back;
static _Atomic(int) faults;
static void on_fault(int number, siginfo_t *info, void *context) {
    (void)number; (void)context;
    atomic_fetch_add(&faults, info->si_addr == (void *)16 ? 1 : 1000);
    siglongjmp(back, 1);
}
static void fault_and_go_on(void) { if (!sigsetjmp(back, 1)) *nowhere = 1; }
static __attribute__((noinline)) int deeper(int n) { volatile char big[4096]; big[0] = (char)n; return n ? deeper(n + 1) + big[0] : 0; }
static _Atomic(int) overflows;
static void on_overflow(int number, siginfo_t *info, void *context) { (void)number; (void)info; (void)context; atomic_fetch_add(&overflows, 1); siglongjmp(back, 1); }

enum { THREADS = 8, CALLS = 20000 };
static _Atomic(uint64_t) good, bad;
static void *play(void *of) {
    uint64_t first = (uint64_t)(uintptr_t)of * CALLS;
    for (uint64_t i = 0; i < CALLS; i++) {
        if (point(first + i) == 1) atomic_fetch_add(&good, 1); else atomic_fetch_add(&bad, 1);
        if (i % 500 == 0) fault_and_go_on();
    }
    return NULL;
}
static void *one_call(void *of) { return (void *)(uintptr_t)(point((uint64_t)(uintptr_t)of) == 1); }
static _Atomic(int) trapped;
static void *trap_and_go_on(void *of) {
    char message[300];
    (void)of;
    int ok = breaks(message, sizeof message) && strlen(message) > 5 && point(1) == 1;
    atomic_store(&trapped, ok);
    printf("NOTE the trap says: %.120s\n", message);
    return NULL;
}
static void *for_ever(void *of) { for (uint64_t i = 1;; i++) point(i * 7 + (uint64_t)(uintptr_t)of); return NULL; }
static long resident_kb(void) { long pages = 0, all; FILE *f = fopen("/proc/self/statm", "r"); if (!f || fscanf(f, "%ld %ld", &all, &pages) != 2) pages = 0; if (f) fclose(f); return pages * 4; }
static void at_exit(void) { printf("PASS the program's own end is reached\n"); fflush(stdout); }

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    uint64_t (*door)(uint32_t) = (uint64_t (*)(uint32_t))dlsym(RTLD_DEFAULT, "lx_door");
    if (door) point = (int (*)(uint64_t))(uintptr_t)door(0);
    if (argc > 1 && !strcmp(argv[1], "child")) return point || getenv("LD_PRELOAD") ? 9 : 5;
    if (argc > 1 && !strcmp(argv[1], "wait")) { if (!point || point(1) != 1) return 1; for (;;) pause(); }
    if (!point) { puts("FAIL the library isn't there"); return 1; }
    breaks = (int (*)(char *, size_t))(uintptr_t)door(1);
    calls = (uint32_t (*)(uint64_t *))dlsym(RTLD_DEFAULT, "lx_calls");
    void (*told)(int *, int *, int *) = (void (*)(int *, int *, int *))(uintptr_t)door(2);
    int at_load, by_call, is_open;
    told(&at_load, &by_call, &is_open);
    check(at_load == 0, "loading the library takes no signal and no signal stack");
    check(is_open && by_call == 0, "it works before main, and its first call changes neither");

    static char stack[65536];
    stack_t own = {.ss_sp = stack, .ss_size = sizeof stack};
    sigaltstack(&own, NULL);
    struct sigaction mine = {.sa_sigaction = on_fault, .sa_flags = SA_SIGINFO | SA_ONSTACK}, found;
    sigaction(SIGSEGV, &mine, NULL);

    pthread_t threads[THREADS];
    for (int i = 0; i < THREADS; i++) pthread_create(&threads[i], NULL, play, (void *)(uintptr_t)i);
    for (int i = 0; i < THREADS; i++) pthread_join(threads[i], NULL);
    uint64_t count = 0;
    calls(&count);
    check(good == THREADS * CALLS && !bad && count == good, "160,000 calls from eight threads of the program all came through, and none touched a signal");
    check(faults == THREADS * CALLS / 500, "each fault of the program's own reached its own handler meanwhile");
    sigaction(SIGSEGV, NULL, &found);
    check(found.sa_sigaction == on_fault, "that handler is still the program's");

    pthread_t one;
    pthread_create(&one, NULL, trap_and_go_on, NULL);
    pthread_join(one, NULL);
    check(trapped, "a trap refuses one call, changes no signal, and the thread goes on");
    check(point(2) == 1, "so do the others");

    int came = 1;
    void *answer;
    for (int i = 0; i < 200; i++) { pthread_create(&one, NULL, one_call, (void *)(uintptr_t)i); pthread_join(one, &answer); came &= answer != NULL; }
    long early = resident_kb();
    for (int i = 0; i < 5000; i++) { pthread_create(&one, NULL, one_call, (void *)(uintptr_t)i); pthread_join(one, &answer); came &= answer != NULL; }
    long late = resident_kb();
    printf("NOTE %ld KB before and %ld KB behind 5,000 threads that called once and ended\n", early, late);
    check(came && late - early < 2000, "threads that end leave nothing behind");

    struct sigaction deep = {.sa_sigaction = on_overflow, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    sigaction(SIGSEGV, &deep, NULL);
    if (!sigsetjmp(back, 1)) deeper(1);
    check(overflows == 1, "a stack that overflows is the program's own business");

    int status = 0;
    pid_t child = fork();
    if (!child) { int ok = point(3) == 1; _exit(ok ? 4 : 1); }
    waitpid(child, &status, 0);
    check(WIFEXITED(status) && WEXITSTATUS(status) == 4, "a forked child can still call");
    child = fork();
    if (!child) { execl(argv[0], argv[0], "child", (char *)NULL); _exit(1); }
    waitpid(child, &status, 0);
    check(WIFEXITED(status) && WEXITSTATUS(status) == 5, "a program that it starts doesn't get the library");

    static const int ends[] = {SIGTERM, SIGINT, SIGSEGV};
    for (int i = 0; i < 3; i++) {
        child = fork();
        if (!child) { setenv("LD_PRELOAD", getenv("LX_LIBRARY"), 1); execl(argv[0], argv[0], "wait", (char *)NULL); _exit(1); }
        usleep(300000);
        kill(child, ends[i]);
        waitpid(child, &status, 0);
        check(WIFSIGNALED(status) && WTERMSIG(status) == ends[i], "a program with the library in it ends by a signal as without");
    }
    atexit(at_exit);
    for (int i = 0; i < 4; i++) pthread_create(&one, NULL, for_ever, (void *)(uintptr_t)i);
    usleep(50000);
    if (failed) return 1;
    printf("END with 7, while four threads are calling\n");
    return 7;
}
