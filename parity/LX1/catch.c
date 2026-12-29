// cc -std=c17 -O2 -pthread catch.c ../../pkg/sys/native/linux/reads.c -Wl,--wrap=sigaction
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

uint32_t sys_catch_begin(void);
void sys_catch_end(void);
void sys_catch_in_child(void);
uint32_t sys_reads_are_caught(uint32_t);
int32_t sys_read_64(uint64_t, uint64_t *);

static int refuse_bus;
int __real_sigaction(int, const struct sigaction *, struct sigaction *);
int __wrap_sigaction(int number, const struct sigaction *action, struct sigaction *old) {
    if (number == SIGBUS && action && refuse_bus) {
        errno = EINVAL;
        return -1;
    }
    return __real_sigaction(number, action, old);
}
static volatile sig_atomic_t calls, later;
static struct sigaction previous;
static void heard(int number) { calls += number == SIGSEGV; }
static void also(int number, siginfo_t *info, void *context) {
    later++;
    previous.sa_sigaction(number, info, context);
}
static void require(int ok) { if (!ok) _exit(1); }
static struct sigaction current(int number) {
    struct sigaction found;
    require(!sigaction(number, NULL, &found));
    return found;
}
static void check_thread(void) {
    uint64_t value, word = 42;
    require(!sys_reads_are_caught(1));
    require(sys_reads_are_caught(1) == 1);
    require(!sys_read_64(1, &value));
    require(sys_read_64((uintptr_t)&word, &value) && value == word);
    require(sys_reads_are_caught(0) == 1);
    require(!sys_reads_are_caught(0));
}
static void failed_begin(void) {
    refuse_bus = 1;
    require(!sys_catch_begin());
    require(current(SIGSEGV).sa_handler == heard && current(SIGBUS).sa_handler == heard);
    refuse_bus = 0;
    require(sys_catch_begin());
    check_thread();
    sys_catch_end();
}
static void one_shot(void) {
    struct sigaction once = {.sa_handler = heard, .sa_flags = SA_RESETHAND};
    require(!sigaction(SIGSEGV, &once, NULL));
    require(sys_catch_begin());
    raise(SIGSEGV);
    require(calls == 1);
    check_thread();
    sys_catch_end();
    require(current(SIGSEGV).sa_handler == SIG_DFL);
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_handler = heard}, NULL));
}
static void chain(void) {
    require(sys_catch_begin());
    struct sigaction next = {.sa_sigaction = also, .sa_flags = SA_SIGINFO};
    require(!sigaction(SIGSEGV, &next, &previous));
    raise(SIGSEGV);
    sys_catch_end();
    require(current(SIGSEGV).sa_sigaction == also);
    require(sys_catch_begin());
    raise(SIGSEGV);
    check_thread();
    sys_catch_end();
    require(calls == 2 && later == 2 && current(SIGSEGV).sa_sigaction == also);
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_handler = heard}, NULL));
}
// A crash reporter installed after the collector calls its predecessor with
// the original fault context. The game's handler can jump out of that chain.
static sigjmp_buf resume;
static void report(int number, siginfo_t *info, void *context) {
    require(number == SIGSEGV && info->si_code == SEGV_ACCERR && context);
    calls++;
    siglongjmp(resume, 1);
}
static void crash(void) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    void *guard = mmap(NULL, page, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    require(guard != MAP_FAILED);
    struct sigaction first = {.sa_sigaction = report, .sa_flags = SA_SIGINFO};
    struct sigaction next = {.sa_sigaction = also, .sa_flags = SA_SIGINFO};
    require(!sigaction(SIGSEGV, &first, NULL));
    require(sys_catch_begin());
    require(!sigaction(SIGSEGV, &next, &previous));
    // The one refused read before we know of the later handler is heard as well.
    for (volatile int hour = 1, own = 0; hour <= 2; hour++, own = 1) {
        if (hour == 2) require(sys_catch_begin());
        if (!sigsetjmp(resume, 1)) {
            (void)*(volatile unsigned char *)guard;
            _exit(2);
        }
        require(calls == hour && later == hour + own);
        for (int read = 0; read < 3; read++) check_thread();
        require(calls == hour && later == hour + 1);
        sys_catch_end();
        require(current(SIGSEGV).sa_sigaction == also);
    }
    require(!munmap(guard, page));
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_handler = heard}, NULL));
}
// Asks for the handler while ours is in, and sets its own between two hours.
static void circle(void) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    void *guard = mmap(NULL, page, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    require(guard != MAP_FAILED);
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_sigaction = report, .sa_flags = SA_SIGINFO}, NULL));
    require(sys_catch_begin());
    previous = current(SIGSEGV);
    sys_catch_end();
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_sigaction = also, .sa_flags = SA_SIGINFO}, NULL));
    for (volatile int hour = 1; hour <= 3; hour++) {
        require(sys_catch_begin());
        check_thread();
        if (!sigsetjmp(resume, 1)) {
            (void)*(volatile unsigned char *)guard;
            _exit(2);
        }
        require(calls == hour && later == hour);
        check_thread();
        sys_catch_end();
        require(current(SIGSEGV).sa_sigaction == also);
    }
    require(!munmap(guard, page));
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_handler = heard}, NULL));
}
// Two handlers set above ours, each within an hour: the reports pass both, ours and then the game's.
static volatile sig_atomic_t second;
static struct sigaction before_second;
static void third(int number, siginfo_t *info, void *context) {
    second++;
    before_second.sa_sigaction(number, info, context);
}
static void two_later(void) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    void *guard = mmap(NULL, page, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    require(guard != MAP_FAILED);
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_sigaction = report, .sa_flags = SA_SIGINFO}, NULL));
    for (int hour = 1; hour <= 2; hour++) {
        require(sys_catch_begin());
        require(!sigaction(SIGSEGV, &(struct sigaction){.sa_sigaction = hour == 1 ? also : third, .sa_flags = SA_SIGINFO}, hour == 1 ? &previous : &before_second));
        check_thread();
        sys_catch_end();
    }
    require(sys_catch_begin());
    int heard_before = later;
    if (!sigsetjmp(resume, 1)) {
        (void)*(volatile unsigned char *)guard;
        _exit(2);
    }
    require(calls == 1 && second == 1 && later == heard_before + 1);
    check_thread();
    sys_catch_end();
    require(!munmap(guard, page));
    require(!sigaction(SIGSEGV, &(struct sigaction){.sa_handler = heard}, NULL));
}
static void child_reset(void) {
    require(sys_catch_begin());
    require(!sys_reads_are_caught(1));
    pid_t child = fork();
    if (child == 0) {
        sys_catch_in_child();
        require(current(SIGSEGV).sa_handler == heard && current(SIGBUS).sa_handler == heard);
        require(!sys_reads_are_caught(0));
        require(sys_catch_begin());
        check_thread();
        sys_catch_end();
        require(current(SIGSEGV).sa_handler == heard && current(SIGBUS).sa_handler == heard);
        _exit(0);
    }
    int status = 0;
    require(child > 0 && waitpid(child, &status, 0) == child && status == 0);
    require(sys_reads_are_caught(0) == 1);
    check_thread();
    sys_catch_end();
}
static pthread_barrier_t together;
static void *reader(void *unused) {
    (void)unused;
    require(sys_catch_begin());
    pthread_barrier_wait(&together);
    pthread_barrier_wait(&together);
    check_thread();
    sys_catch_end();
    return NULL;
}
static void concurrent(void) {
    pthread_t worker;
    require(!pthread_barrier_init(&together, NULL, 2));
    require(!pthread_create(&worker, NULL, reader, NULL));
    require(sys_catch_begin());
    pthread_barrier_wait(&together);
    check_thread();
    sys_catch_end();
    pthread_barrier_wait(&together);
    require(!pthread_join(worker, NULL));
    pthread_barrier_destroy(&together);
}
static int run(const char *name, void (*test)(void)) {
    pid_t child = fork();
    if (child == 0) {
        alarm(4);
        struct sigaction own = {.sa_handler = heard};
        require(!sigaction(SIGSEGV, &own, NULL) && !sigaction(SIGBUS, &own, NULL));
        test();
        require(current(SIGSEGV).sa_handler == heard && current(SIGBUS).sa_handler == heard);
        _exit(0);
    }
    int status = 0;
    int ok = child > 0 && waitpid(child, &status, 0) == child && status == 0;
    printf("%s %s (status %d)\n", ok ? "PASS" : "FAIL", name, status);
    return !ok;
}
int main(void) {
    int bad = run("partial installation rolls back", failed_begin);
    bad += run("one-shot between installing and reading", one_shot);
    bad += run("two overlapping readers", concurrent);
    bad += run("later handler chains across hours", chain);
    bad += run("a later handler reports each real fault once across hours", crash);
    bad += run("a handler that calls ours back hears each real fault once", circle);
    bad += run("two later handlers hear each real fault once", two_later);
    bad += run("child restores the process and its thread after fork", child_reset);
    return bad != 0;
}
