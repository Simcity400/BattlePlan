#include "alone.h"
#include <fcntl.h>
#include <setjmp.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

int says(int ok, const char *what) { printf("%s %s\n", ok ? "PASS" : "FAIL", what); fflush(stdout); return ok; }

static HANDLE bell;
static _Atomic(u32) word;
static _Atomic(DWORD) other;
static DWORD sets_later(void *unused) {
    (void)unused;
    atomic_store(&other, (DWORD)syscall(SYS_gettid));
    Sleep(50);
    SetEvent(bell);
    Sleep(50);
    atomic_store(&word, 1);
    WakeByAddressSingle(&word);
    return 0;
}
int system_tests(void) {
    int ok = 1;
    u32 nothing = 0;
    LARGE_INTEGER second, from, to;
    FILETIME unused, kernel, user;
    char state;
    u64 u, k, cycles;
    bell = system_event();
    ok &= says(SetEvent(bell) && SetEvent(bell) && WaitForSingleObject(bell, INFINITE) == WAIT_OBJECT_0 && WaitForSingleObject(bell, 0) == WAIT_TIMEOUT, "an event lets one through and is shut again");
    HANDLE thread = system_thread(sets_later, 1 << 20);
    ok &= says(WaitForSingleObject(bell, 5) == WAIT_TIMEOUT && WaitForSingleObject(bell, 5000) == WAIT_OBJECT_0, "it wakes who waits for it");
    ok &= says(WaitForSingleObject(thread, 1) == WAIT_TIMEOUT && GetThreadId(thread) == atomic_load(&other) && GetThreadId(GetCurrentThread()) == GetCurrentThreadId(), "a thread that runs, and its number");
    while (!atomic_load(&word)) WaitOnAddress(&word, &nothing, sizeof nothing, INFINITE);
    ok &= says(WaitForSingleObject(thread, 5000) == WAIT_OBJECT_0 && WaitForSingleObject(thread, 0) == WAIT_OBJECT_0, "a thread that is over");
    Sleep(50);
    ok &= says(GetThreadId(thread) == atomic_load(&other) && GetThreadTimes(thread, &unused, &unused, &kernel, &user) && QueryThreadCycleTime(thread, &cycles) && cycles, "it still has its number and its times, until its handle is closed");
    ok &= says(CloseHandle(thread) && CloseHandle(bell), "and is closed");
    QueryPerformanceFrequency(&second);
    QueryPerformanceCounter(&from);
    Sleep(20);
    QueryPerformanceCounter(&to);
    ok &= says(second.QuadPart == 10000000 && to.QuadPart - from.QuadPart >= 200000 && to.QuadPart - from.QuadPart < 20000000, "the counter goes in steps of 100 ns");
    ok &= says(system_thread_now(GetCurrentThreadId(), &state, &u, &k) && state == 'R' && !system_thread_now(1, &state, &u, &k), "the system says that we run, and nothing of another program");
    ok &= says(GetThreadTimes(GetCurrentThread(), &unused, &unused, &kernel, &user) && GetProcessTimes(NULL, &unused, &unused, &kernel, &user) && QueryThreadCycleTime(GetCurrentThread(), &cycles) && cycles, "how long we have worked");
    uint8_t *room = VirtualAlloc(NULL, 0x11000, MEM_RESERVE, PAGE_NOACCESS);
    ok &= says(room && !((u64)room & 0xffff) && VirtualAlloc(room + 0x8000, 0x9000, MEM_COMMIT, PAGE_READWRITE) == room + 0x8000, "memory at a multiple of 64 KB");
    memset(room + 0x8000, 1, 0x9000);
    ok &= says(room[0x10fff] == 1 && VirtualFree(room, 0, MEM_RELEASE), "it can be used and goes again");
    return ok;
}

int32_t sys_read_8(uint64_t from, uint64_t *to), sys_read_64(uint64_t from, uint64_t *to), sys_read_bytes(uint64_t from, uint8_t *to, size_t length);
static sigjmp_buf back;
static volatile int first_heard, second_heard;
static struct sigaction before_second;
static volatile int *volatile nowhere = (volatile int *)24;
static void first_handler(int number, siginfo_t *info, void *context) { (void)number; (void)context; first_heard = first_heard + (info->si_addr == (void *)24); siglongjmp(back, 1); }
static void second_handler(int number, siginfo_t *info, void *context) { second_heard = second_heard + 1; before_second.sa_sigaction(number, info, context); }
static void faults(void) { if (!sigsetjmp(back, 1)) *nowhere = 1; }

static int flag_pipe = -1;
static volatile sig_atomic_t nodefer_depth;
static volatile int observed_usr1, observed_usr2, observed_segv, observed_num;
static void resethand_plain(int number) {
    char mark = (char)(number == SIGSEGV ? 'P' : '?');
    ssize_t n = write(flag_pipe, &mark, 1);
    (void)n;
}
static void resethand_info(int number, siginfo_t *info, void *context) {
    (void)context;
    char mark = (char)(number == SIGSEGV && info->si_addr == (void *)24 ? 'I' : '?');
    ssize_t n = write(flag_pipe, &mark, 1);
    (void)n;
}
static void resethand_jumps(int number, siginfo_t *info, void *context) {
    (void)number; (void)info; (void)context;
    char mark = 'J';
    ssize_t n = write(flag_pipe, &mark, 1);
    (void)n;
    siglongjmp(back, 1);
}
static void mask_plain(int number) {
    sigset_t m;
    pthread_sigmask(SIG_SETMASK, NULL, &m);
    observed_num = number;
    observed_usr1 = sigismember(&m, SIGUSR1);
    observed_usr2 = sigismember(&m, SIGUSR2);
    observed_segv = sigismember(&m, SIGSEGV);
    siglongjmp(back, 1);
}
static void nodefer_handler(int number, siginfo_t *info, void *context) {
    (void)number; (void)info; (void)context;
    sigset_t m;
    pthread_sigmask(SIG_SETMASK, NULL, &m);
    observed_usr2 = sigismember(&m, SIGUSR2);
    observed_segv = sigismember(&m, SIGSEGV);
    if (++nodefer_depth == 1) *nowhere = 1;
    siglongjmp(back, 1);
}
static void chain_open(int number, siginfo_t *info, void *context) {
    if (before_second.sa_flags & SA_SIGINFO) before_second.sa_sigaction(number, info, context);
    else before_second.sa_handler(number);
}
static int run_resethand_child(int with_us, int with_info, int jumps) {
    int fds[2];
    if (pipe(fds)) return 0;
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        close(fds[0]);
        flag_pipe = fds[1];
        alarm(2);
        struct sigaction sa = {0};
        sa.sa_flags = SA_RESETHAND | (with_info ? SA_SIGINFO : 0);
        if (jumps) sa.sa_sigaction = resethand_jumps;
        else if (with_info) sa.sa_sigaction = resethand_info;
        else sa.sa_handler = resethand_plain;
        sigaction(SIGSEGV, &sa, NULL);
        if (with_us && !sys_catch_begin()) _exit(91);
        if (jumps) {
            if (!sigsetjmp(back, 1)) *nowhere = 1;
            if (with_us) sys_catch_end();
            struct sigaction cur;
            if (sigaction(SIGSEGV, NULL, &cur) || cur.sa_handler != SIG_DFL) _exit(92);
        }
        *nowhere = 1;
        _exit(93);
    }
    close(fds[1]);
    char buf[8];
    ssize_t got = read(fds[0], buf, sizeof buf);
    close(fds[0]);
    int st = 0;
    waitpid(child, &st, 0);
    char want = jumps ? 'J' : with_info ? 'I' : 'P';
    return WIFSIGNALED(st) && WTERMSIG(st) == SIGSEGV && got == 1 && buf[0] == want;
}
static int run_flags_child(void) {
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        alarm(2);
        struct sigaction a = {.sa_handler = mask_plain};
        sigemptyset(&a.sa_mask);
        sigaddset(&a.sa_mask, SIGUSR1);
        sigaction(SIGSEGV, &a, NULL);
        if (!sys_catch_begin()) _exit(1);
        observed_num = observed_usr1 = observed_usr2 = observed_segv = -1;
        faults();
        if (observed_num != SIGSEGV || observed_usr1 != 1 || observed_usr2 != 0 || observed_segv != 1) _exit(2);
        sys_catch_end();
        _exit(0);
    }
    int st = 0;
    waitpid(child, &st, 0);
    return WIFEXITED(st) && WEXITSTATUS(st) == 0;
}
static int run_chained_direct_child(int with_us) {
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        alarm(2);
        struct sigaction a = {.sa_handler = mask_plain, .sa_flags = (int)SA_RESETHAND};
        sigemptyset(&a.sa_mask);
        sigaddset(&a.sa_mask, SIGUSR1);
        sigaction(SIGSEGV, &a, NULL);
        if (with_us && !sys_catch_begin()) _exit(1);
        struct sigaction b = {.sa_sigaction = chain_open, .sa_flags = SA_SIGINFO | SA_NODEFER};
        sigemptyset(&b.sa_mask);
        sigaction(SIGSEGV, &b, &before_second);
        for (int round = 0; round < 2; round++) {
            observed_num = observed_usr1 = observed_usr2 = observed_segv = -1;
            faults();
            if (observed_num != SIGSEGV || observed_usr1 != 0 || observed_usr2 != 0 || observed_segv != 0) _exit(2 + round);
        }
        _exit(0);
    }
    int st = 0;
    waitpid(child, &st, 0);
    return WIFEXITED(st) && WEXITSTATUS(st) == 0;
}
static int run_nodefer_child(void) {
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        alarm(2);
        // SA_NODEFER with SIGUSR2 in mask: SIGSEGV is unblocked and re-enters once.
        struct sigaction a = {.sa_sigaction = nodefer_handler, .sa_flags = SA_SIGINFO | SA_NODEFER};
        sigemptyset(&a.sa_mask);
        sigaddset(&a.sa_mask, SIGUSR2);
        sigaction(SIGSEGV, &a, NULL);
        if (!sys_catch_begin()) _exit(1);
        nodefer_depth = 0;
        observed_usr2 = observed_segv = -1;
        faults();
        if (nodefer_depth != 2 || observed_usr2 != 1 || observed_segv != 0) _exit(2);
        sys_catch_end();
        // SA_NODEFER with SIGSEGV explicitly in sa_mask: SIGSEGV stays blocked.
        struct sigaction c = {.sa_handler = mask_plain, .sa_flags = SA_NODEFER};
        sigemptyset(&c.sa_mask);
        sigaddset(&c.sa_mask, SIGSEGV);
        sigaction(SIGSEGV, &c, NULL);
        if (!sys_catch_begin()) _exit(3);
        observed_segv = -1;
        faults();
        if (observed_segv != 1) _exit(4);
        sys_catch_end();
        _exit(0);
    }
    int st = 0;
    waitpid(child, &st, 0);
    return WIFEXITED(st) && WEXITSTATUS(st) == 0;
}
static _Atomic(int) race_stop, race_pause, race_paused;
static struct sigaction race_reinstall_sa;
static void race_oneshot_jump(int number) { (void)number; siglongjmp(back, 1); }
static void race_reinstall_jump(int number) {
    sigaction(number, &race_reinstall_sa, NULL);
    siglongjmp(back, 1);
}
static void *race_hours(void *unused) {
    (void)unused;
    while (!atomic_load_explicit(&race_stop, memory_order_relaxed)) {
        if (atomic_load_explicit(&race_pause, memory_order_acquire)) {
            atomic_store_explicit(&race_paused, 1, memory_order_release);
            while (atomic_load_explicit(&race_pause, memory_order_acquire) && !atomic_load_explicit(&race_stop, memory_order_relaxed)) sched_yield();
            atomic_store_explicit(&race_paused, 0, memory_order_release);
            continue;
        }
        sys_catch_begin();
        sys_catch_end();
    }
    return NULL;
}
static int run_resethand_race_child(int reinstalls) {
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        alarm(5);
        atomic_store(&race_stop, 0);
        atomic_store(&race_pause, 0);
        atomic_store(&race_paused, 0);
        struct sigaction a = {.sa_handler = reinstalls ? race_reinstall_jump : race_oneshot_jump, .sa_flags = (int)SA_RESETHAND};
        sigemptyset(&a.sa_mask);
        race_reinstall_sa = a;
        sigaction(SIGSEGV, &a, NULL);
        sigset_t all, old;
        sigfillset(&all);
        pthread_t worker;
        pthread_sigmask(SIG_BLOCK, &all, &old);
        pthread_create(&worker, NULL, race_hours, NULL);
        pthread_sigmask(SIG_SETMASK, &old, NULL);
        if (reinstalls) {
            for (int i = 0; i < 4000; i++) faults();
        } else {
            for (int i = 0; i < 1500; i++) {
                sigaction(SIGSEGV, &a, NULL);
                faults();
                atomic_store_explicit(&race_pause, 1, memory_order_release);
                while (!atomic_load_explicit(&race_paused, memory_order_acquire)) sched_yield();
                struct sigaction cur;
                sigaction(SIGSEGV, NULL, &cur);
                if (cur.sa_handler != SIG_DFL) _exit(71);
                atomic_store_explicit(&race_pause, 0, memory_order_release);
            }
        }
        atomic_store(&race_stop, 1);
        pthread_join(worker, NULL);
        _exit(0);
    }
    int st = 0;
    waitpid(child, &st, 0);
    return WIFEXITED(st) && WEXITSTATUS(st) == 0;
}
static volatile int observed_onstack;
static void onstack_handler(int number) {
    (void)number;
    stack_t alt;
    sigaltstack(NULL, &alt);
    observed_onstack = (alt.ss_flags & SS_ONSTACK) != 0;
    siglongjmp(back, 1);
}
static int run_onstack_child(int want_onstack) {
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        static uint8_t alt_buf[65536];
        alarm(2);
        stack_t ss = {.ss_sp = alt_buf, .ss_size = sizeof alt_buf};
        if (sigaltstack(&ss, NULL)) _exit(1);
        struct sigaction a = {.sa_handler = onstack_handler, .sa_flags = want_onstack ? SA_ONSTACK : 0};
        sigemptyset(&a.sa_mask);
        sigaction(SIGSEGV, &a, NULL);
        if (!sys_catch_begin()) _exit(2);
        observed_onstack = -1;
        faults();
        sys_catch_end();
        _exit(observed_onstack == want_onstack ? 0 : 3);
    }
    int st = 0;
    waitpid(child, &st, 0);
    return WIFEXITED(st) && WEXITSTATUS(st) == 0;
}
// Fail the second installation, after the first disposition has changed.
static int refuse_bus;
extern int __real_sigaction(int number, const struct sigaction *action, struct sigaction *previous);
int __wrap_sigaction(int number, const struct sigaction *action, struct sigaction *previous) {
    if (refuse_bus && number == SIGBUS && action) {
        errno = EINVAL;
        return -1;
    }
    return __real_sigaction(number, action, previous);
}
int read_tests(void) {
    enum { PAGE_SIZE_HERE = 4096, NEAR_END = 47 };
    int ok = 1;
    ok &= says(run_resethand_child(0, 0, 0) && run_resethand_child(1, 0, 0), "SA_RESETHAND without SA_SIGINFO runs once and ends with SIGSEGV");
    ok &= says(run_resethand_child(0, 1, 0) && run_resethand_child(1, 1, 0), "SA_RESETHAND with SA_SIGINFO runs once and ends with SIGSEGV");
    ok &= says(run_resethand_child(1, 1, 1), "SA_RESETHAND leaves SIG_DFL behind after sys_catch_end");
    ok &= says(run_resethand_race_child(0), "SA_RESETHAND does not run twice when sys_catch_end runs beside it");
    ok &= says(run_resethand_race_child(1), "SA_RESETHAND that reinstalls itself is not overwritten by SIG_DFL");
    ok &= says(run_onstack_child(0) && run_onstack_child(1), "SA_ONSTACK matches the handler before us");
    ok &= says(run_flags_child(), "the previous handler's mask and non-SA_SIGINFO form are honoured");
    ok &= says(run_chained_direct_child(0) && run_chained_direct_child(1), "a direct call from a later handler applies neither SA_RESETHAND nor mask");
    ok &= says(run_nodefer_child(), "SA_NODEFER lets a nested fault re-enter unless the signal is in sa_mask");
    uint8_t *pages = mmap(NULL, 2 * PAGE_SIZE_HERE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), copy[64];
    if (pages == MAP_FAILED) return says(0, "memory for the test");
    u64 value = 0, end = (u64)pages + PAGE_SIZE_HERE;
    struct sigaction own = {.sa_sigaction = first_handler, .sa_flags = SA_SIGINFO}, chained = {.sa_sigaction = second_handler, .sa_flags = SA_SIGINFO}, now;
    for (int i = 0; i < PAGE_SIZE_HERE; i++) pages[i] = (uint8_t)i;
    mprotect(pages + PAGE_SIZE_HERE, PAGE_SIZE_HERE, PROT_NONE);
    sigaction(SIGSEGV, &own, NULL);
    refuse_bus = 1;
    int failed = !sys_catch_begin();
    refuse_bus = 0;
    ok &= says(failed && !sigaction(SIGSEGV, NULL, &now) && now.sa_sigaction == first_handler,
               "a failed SIGBUS installation gives the game's SIGSEGV handler back");
    ok &= says(sys_catch_begin() && !sys_reads_are_caught(1), "our handler is in");
    ok &= says(sys_read_64(end - 8, &value) && value == 0xfffefdfcfbfaf9f8 && !sys_read_64(end - 7, &value) && !sys_read_8(8, &value) && !sys_read_64(1ull << 63, &value), "plain loads up to the last byte, and a refusal behind it");
    ok &= says(sys_read_bytes(end - NEAR_END, copy, NEAR_END) && !memcmp(copy, pages + PAGE_SIZE_HERE - NEAR_END, NEAR_END) && !sys_read_bytes(end - NEAR_END, copy, NEAR_END + 1), "47 bytes at the end, and not 48");
    for (int i = 0; i < 3; i++) faults();
    ok &= says(first_heard == 3, "a fault of the game's own goes to its handler, each time");
    sigaction(SIGSEGV, &chained, &before_second);
    faults();
    ok &= says(first_heard == 4 && second_heard == 1, "a handler that came later calls ours, and ours the first one");
    sys_catch_end();
    sigaction(SIGSEGV, NULL, &now);
    ok &= says(now.sa_sigaction == second_handler, "we leave a handler that isn't ours");
    ok &= says(sys_catch_begin() != 0, "our handler is in for the next hour");
    for (int i = 0; i < 3; i++) faults();
    ok &= says(first_heard == 7 && second_heard == 4, "the later one calls the one that calls it, and it ends with the first");
    sys_catch_end();
    ok &= says(sys_reads_are_caught(0) == 1 && !sys_read_64(end - 7, &value) && sys_read_64((u64)pages, &value), "without a handler the system copies");
    signal(SIGSEGV, SIG_DFL);
    munmap(pages, 2 * PAGE_SIZE_HERE);
    return ok;
}

int file_tests(const char *folder) {
    char path[1100], text[8] = {0};
    int ok = 1;
    size_t length = (size_t)snprintf(path, sizeof path, "%s/finalize.lock", folder);
    ok &= says(!core_native_claim((const uint8_t *)path, length) && core_native_claim((const uint8_t *)path, length) == EWOULDBLOCK, "a lock that somebody has is refused as busy");
    ok &= says(CloseHandle((HANDLE)core_held(OUTPUT)) && !core_native_claim((const uint8_t *)path, length), "and is free when it is let go");
    CloseHandle((HANDLE)core_held(OUTPUT));
    core_hold(OUTPUT, 0);
    ok &= says(core_native_session_at((const uint8_t *)folder, strlen(folder), 1, 2) && core_has_session() && core_file_write(STATUS_FILE, (const uint8_t *)"older", 5) && core_file_write(STATUS_FILE, (const uint8_t *)"new", 3), "a status is written over the last one");
    snprintf(path, sizeof path, "%s/status.json", folder);
    int file = open(path, O_RDONLY);
    ok &= says(file >= 0 && read(file, text, sizeof text) == 3 && !memcmp(text, "new", 3), "it holds the new words alone");
    if (file >= 0) close(file);
    length = (size_t)snprintf(path, sizeof path, "%s/status.json.tmp", folder);
    ok &= says(access(path, F_OK) != 0 && core_native_open(DETAIL, (const uint8_t *)path, length, 0, 0) == ENOENT, "a file that isn't there is refused with its number");
    core_files_anew();
    ok &= says(!core_has_session(), "the next recording begins without files");
    return ok;
}

int main(int count, char **words) {
    if (count == 2 && !strcmp(words[1], "between")) return play_between();
    if (count == 2 && !strcmp(words[1], "broken-notes")) return play_broken_notes();
    if (count == 3 && !strcmp(words[1], "play")) return play(words[2]);
    if (count != 3 || strcmp(words[1], "test")) return 64;
    core_wide = core_wide_kind();
    core_notes_begin(1);
    core_times_start();
    if (!says(system_reaches_all() && core_threads_begin(), "the collector begins")) return 1;
    hooks_begin();
    int ok = system_tests() & read_tests() & file_tests(words[2]) & shell_tests();
    puts(ok ? "all passed" : "some failed");
    return ok ? 0 : 1;
}
