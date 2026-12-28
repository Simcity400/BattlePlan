#include "linux.h"
#include "../../collector/native/ledger.h"
#include "../../../pkg/collector/native/crew.h"
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>

#define OWN "the collector's own thread"
enum { STACK = 16 << 20, LONGEST_WORD = 8192 };
enum { NOTHING_TO_DO = 1, LOOK_NOW, BEGIN_NOW };
enum { GOES_ON = 1, CALLED_OFF };
enum { ANSWER_WAITS = 2 };
enum { LOOKS_EVERY = 100, WHILE_ONE_WAITS = 20, TELLS_EVERY = 1000, LAST_HOUR = 1000, OLD_CALLS = 60000 };

HANDLE core_thread(LPTHREAD_START_ROUTINE run) { return core_reach(AT_THREAD) ? NULL : system_thread(run, STACK); }

void core_let_go(HANDLE handle) { CloseHandle(handle); }
static HANDLE held[HANDLES];
void core_hold(u32 which, u64 handle) { held[which] = (HANDLE)handle; }
u64 core_held(u32 which) { return (u64)held[which]; }
static void let_go(u32 which) {
    HANDLE handle = held[which];
    held[which] = NULL;
    CloseHandle(handle);
}

static _Atomic(u32) called_off;
void core_call_off(void) { atomic_store(&called_off, 1); }
u32 core_is_called_off(void) { return atomic_load(&called_off); }
void core_staying(uint8_t *out, size_t room, u64 *length) { (void)out; (void)room; *length = 0; }

static int link_file = -1;
static u32 has_answered;
void core_native_say(const uint8_t *text, size_t length) {
    ssize_t sent;
    has_answered = 1;
    if (link_file < 0) return;
    do sent = send(link_file, text, length, MSG_NOSIGNAL | MSG_DONTWAIT); while (sent < 0 && errno == EINTR);
}
static void say(const char *text) { core_native_say((const uint8_t *)text, strlen(text)); }

typedef struct Inherited { i32 link, library; u64 others; } Inherited;
extern u32 core_native_inherited(const uint8_t *variable, size_t variable_length, const uint8_t *preload, size_t preload_length, Inherited *out);
extern u32 core_native_load(i32 library);
extern u32 core_native_hear(const uint8_t *packet, size_t length);
extern u32 core_native_ended(void);
extern u32 core_native_begin(void);
extern u32 core_native_is_called_off(void);
extern u32 core_native_release(void);
extern u32 core_keep_last_fields(void);
extern u32 core_native_forget(void);
extern u32 core_tell(u32 has_ended);
extern u32 core_write_end(void);
extern u32 core_look_for_requests(void);
typedef struct Words { const char *variable, *preload; Inherited *out; } Words;
typedef struct Packet { const uint8_t *text; size_t length; } Packet;
static u32 inherits(void *of) { Words *w = of; return core_native_inherited((const uint8_t *)w->variable, strlen(w->variable), (const uint8_t *)w->preload, strlen(w->preload), w->out); }
static u32 loads(void *library) { return core_native_load(*(i32 *)library); }
static u32 hears(void *of) { Packet *p = of; return core_native_hear(p->text, p->length); }
static u32 has_ended(void *unused) { (void)unused; return core_native_ended(); }
static u32 begins(void *unused) { (void)unused; return core_native_begin(); }
static u32 looks(void *unused) { (void)unused; return core_native_is_called_off(); }
static u32 keeps_last_fields(void *unused) { (void)unused; return core_keep_last_fields(); }
static u32 releases(void *unused) { (void)unused; return core_native_release(); }
static u32 forgets(void *unused) { (void)unused; return core_native_forget(); }
static u32 tells(void *ended) { return core_tell(ended != NULL); }
static u32 writes_end(void *unused) { (void)unused; return core_write_end(); }
static u32 looks_for_requests(void *unused) { (void)unused; return core_look_for_requests(); }
static u32 step(u32 (*what)(void *), void *of) {
    if (core_answer((void *)what, of, OWN)) return 1;
    return !atomic_load(&core_gone) && blood_cdylib_last_trap() && core_answer((void *)what, of, OWN);
}

static u32 hear(int milliseconds) {
    static uint8_t packet[LONGEST_WORD];
    struct pollfd end = {.fd = link_file, .events = POLLIN};
    if (link_file < 0) { Sleep(milliseconds < 0 ? INFINITE : (DWORD)milliseconds); return NOTHING_TO_DO; }
    if (poll(&end, 1, milliseconds) <= 0) return NOTHING_TO_DO;
    ssize_t length = recv(link_file, packet, sizeof packet, MSG_DONTWAIT);
    if (length <= 0) {
        if (length < 0 && (errno == EAGAIN || errno == EINTR)) return NOTHING_TO_DO;
        close(link_file);
        link_file = -1;
        return NOTHING_TO_DO;
    }
    static const char begin[] = "begin /";
    enum { WORD_AND_SPACE = sizeof begin - 2 };
    Packet of = {packet, (size_t)length};
    if (atomic_load(&core_gone)) return length > WORD_AND_SPACE && !memcmp(packet, begin, sizeof begin - 1) && core_native_folder_is(packet + WORD_AND_SPACE, (size_t)length - WORD_AND_SPACE) ? BEGIN_NOW : NOTHING_TO_DO;
    return core_answer(hears, &of, OWN);
}

static u32 hear_the_rest(void) {
    u32 last = NOTHING_TO_DO;
    for (struct pollfd end = {.fd = link_file, .events = POLLIN}; link_file >= 0 && poll(&end, 1, 0) > 0;) if (hear(0) == BEGIN_NOW) last = BEGIN_NOW;
    return last;
}

static void watch_over(void) {
    u32 requests = 0;
    core_answer(tells, NULL, OWN);
    core_step("ready", NULL, -1);
    core_say_ready();
    for (u64 told = GetTickCount64(); !atomic_load(&core_stopped) && !core_is_called_off();) {
        hear(requests == ANSWER_WAITS ? WHILE_ONE_WAITS : LOOKS_EVERY);
        if (core_answer(looks, NULL, OWN) == CALLED_OFF) break;
        requests = core_answer(looks_for_requests, NULL, OWN);
        if (GetTickCount64() - told < TELLS_EVERY) continue;
        told = GetTickCount64();
        core_answer(tells, NULL, OWN);
    }
}

static u64 session;
void core_session_is(u64 id) { session = id; }
static u32 is_opened;
void core_recording_opened(void) { is_opened = 1; }
static void tell_plainly(void) {
    static char error[600], text[1200];
    Account account;
    u64 length = 0;
    core_account(&account);
    core_reason((uint8_t *)error, sizeof error - 1, &length);
    error[length] = 0;
    for (char *c = error; *c; c++) if (*c < ' ' || *c > '~' || *c == '"' || *c == '\\') *c = '?';
    int n = snprintf(text, sizeof text, "{\"state\":\"detached\",\"session\":%llu,\"drain_complete\":false,\"error\":\"%s\",\"hours\":%llu,\"dropped_frames\":%llu}", (unsigned long long)session, error, (unsigned long long)account.written, (unsigned long long)account.lost);
    core_file_write(STATUS_FILE, (const uint8_t *)text, (size_t)n);
}

static void still_writing(u64 waiting) {
    enum { TELL_AGAIN = 10000 };
    static u64 told;
    if (!atomic_load(&core_stopped)) core_answer(tells, NULL, OWN);
    if (told && GetTickCount64() - told < TELL_AGAIN) return;
    told = GetTickCount64();
    core_step("still_writing", NULL, (i64)waiting);
}

static u32 is_spoilt(void) { return atomic_load(&core_gone) || atomic_load(&core_stopped) == TRAPPED; }
static void finish(void) {
    static char error[600];
    u64 length = 0;
    Account account;
    core_phase = P_TEARDOWN;
    core_step("detach_requested", NULL, -1);
    core_hours_close();
    for (u64 until = 0; core_unread() && !atomic_load(&core_stopped) && !core_is_called_off(); Sleep(1)) {
        if (!until || core_telling()) until = GetTickCount64() + LAST_HOUR;
        if (GetTickCount64() >= until) break;
    }
    core_step("final_hour_read", NULL, !core_unread());
    int all_end = core_reader_stop();
    all_end &= core_crew_stop(CREW_READERS);
    core_close();
    core_answers_end();
    core_step("acquisitions_quiet", NULL, -1);
    all_end &= core_spool_finish(still_writing);
    all_end &= core_crew_stop(CREW_WRITERS);
    core_account(&account);
    if (account.lost) core_step("unread_hours_lost", NULL, (i64)account.lost);
    if (account.worlds_unread) core_step("unread_worlds_lost", NULL, (i64)account.worlds_unread);
    if (account.worlds_unread && !account.frames) core_stop(FAILED, "the world of the game", "it couldn't be read, so nothing is recorded");
    if (is_opened || held[RECORDING]) step(writes_end, NULL);
    let_go(RECORDING);
    if (is_opened && all_end) core_tell_detached();
    else if (is_opened) core_step("history_not_released: a thread that may use its files doesn't end", NULL, -1);
    core_step("spool_finished", NULL, -1);
    core_answer(keeps_last_fields, NULL, OWN);
    int is_free = step(releases, NULL);

    core_phase = P_STATUS;
    if (core_has_session() && !step(tells, (void *)1)) tell_plainly();
    is_free &= step(forgets, NULL);
    int reader_ended = core_reader() ? WaitForSingleObject(core_reader(), 0) == WAIT_OBJECT_0 : !atomic_load(&core_gone);
    if (all_end && !atomic_load(&core_gone)) core_reader_close();
    if (reader_ended) core_notes_release();
    else core_notes_release_spare();
    if (!all_end || !is_free) core_stop(TRAPPED, OWN, "what this recording held in the game can't be given back");
    if (core_reason((uint8_t *)error, sizeof error - 1, &length)) { error[length] = 0; core_write_beside("bin/collector.error.txt", error); }
    core_step("done", NULL, -1);
    let_go(OUTPUT); core_witness_close(); let_go(PROGRESS);
    core_say_done();
}
static void make_ready(void) {
    core_notes_anew();
    core_ledger_anew();
    core_marks_anew();
    core_gate_anew();
    core_shells_anew();
    core_times_anew();
    core_threads_anew();
    core_progress_anew();
    core_moments_anew();
    atomic_store(&core_was_refused, 0);
    core_files_anew();
    atomic_store(&called_off, 0);
    session = is_opened = 0;
}
static void record(void) {
    static u32 is_later;
    if (is_spoilt()) {
        core_write_beside("bin/collector.error.txt", "the collector broke off in this game before; quit the game and launch it again");
        core_say_done();
        return;
    }
    core_phase = P_BOOTSTRAP;
    if (is_later && !core_calls_end(OLD_CALLS)) core_stop(FAILED, OWN, "a call of the game from the recording before is still under way");
    else if (!is_spoilt()) { core_notes_anew(); core_ledger_anew(); core_threads_anew(); core_times_anew(); }
    is_later = 1;
    if (!atomic_load(&core_stopped) && core_answer(begins, NULL, OWN)) {
        core_phase = P_CALLBACK;
        watch_over();
    }
    finish();
    if (!is_spoilt()) make_ready();
}

static DWORD run(void *unused) {
    (void)unused;
    while (link_file >= 0) {
        u32 order = hear(-1);
        while (order == BEGIN_NOW) {
            record();
            order = hear_the_rest();
            if (order != BEGIN_NOW) order = core_answer(has_ended, NULL, OWN);
            say("over");
        }
    }
    return 0;
}

uint8_t core_wide;
uint8_t core_wide_kind(void) {
    enum { SAVED_BY_SYSTEM = 1 << 27, AVX = 1 << 28, XMM_AND_YMM = 6, AVX512F_AND_DQ = 1 << 16 | 1 << 17, ZMM_HI256 = 0x46, XSAVE_LEAF = 0x0d, XGETBV1 = 1 << 2 };
    int words[4];
    u32 low, high;
    __cpuid(words, 0);
    int max_leaf = words[0];
    int is_intel = words[1] == 0x756e6547 && words[3] == 0x49656e69 && words[2] == 0x6c65746e;
    __cpuid(words, 1);
    if ((words[2] & (SAVED_BY_SYSTEM | AVX)) != (SAVED_BY_SYSTEM | AVX)) return 0;
    __asm__ volatile("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    if ((low & XMM_AND_YMM) != XMM_AND_YMM) return 0;
    int has_512 = 0;
    if (max_leaf >= 7) {
        __asm__ volatile("cpuid" : "=a"(words[0]), "=b"(words[1]), "=c"(words[2]), "=d"(words[3]) : "a"(7), "c"(0));
        has_512 = (words[1] & AVX512F_AND_DQ) == AVX512F_AND_DQ && (low & ZMM_HI256) == ZMM_HI256;
    }
    if (!has_512) return 1;
    if (!is_intel || max_leaf < XSAVE_LEAF) return 2;
    __asm__ volatile("cpuid" : "=a"(words[0]), "=b"(words[1]), "=c"(words[2]), "=d"(words[3]) : "a"(XSAVE_LEAF), "c"(1));
    return (words[0] & XGETBV1) ? 3 : 2;
}
static int start_thread(void) {
    static const int own_faults[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT};
    sigset_t all, before;
    sigfillset(&all);
    for (size_t i = 0; i < ARRAYSIZE(own_faults); i++) sigdelset(&all, own_faults[i]);
    pthread_sigmask(SIG_BLOCK, &all, &before);
    HANDLE thread = system_thread(run, STACK);
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    return CloseHandle(thread);
}

static int is_ours;
static void before_a_fork(void) { core_ledger_holds(); core_notes_hold(); }
static void behind_a_fork(void) { core_notes_let_go(); core_ledger_lets_go(); }
static void in_child(void) {
    sys_catch_in_child();
    core_gate_ends();
    atomic_store(&core_stopped, FAILED);
    behind_a_fork();
    for (u32 which = 0; which < HANDLES; which++) let_go(which);
    if (link_file >= 0) close(link_file);
    link_file = -1;
}
__attribute__((constructor)) static void loaded(void) {
    static char refusal[700];
    Inherited in = {-1, -1, 0};
    Words words = {getenv("BATTLEPLAN_COLLECTOR"), getenv("LD_PRELOAD"), &in};
    if (!words.variable || !words.preload || !core_answer(inherits, &words, OWN) || in.link < 0) return;
    if (words.preload[in.others]) setenv("LD_PRELOAD", words.preload + in.others, 1); else unsetenv("LD_PRELOAD");
    unsetenv("BATTLEPLAN_COLLECTOR");
    fcntl(in.link, F_SETFD, FD_CLOEXEC);
    fcntl(in.library, F_SETFD, FD_CLOEXEC);
    link_file = in.link;
    core_wide = core_wide_kind();
    core_notes_begin(1);
    core_times_start();
    const char *why = !system_reaches_all() ? "this Linux is too old: it has no membarrier" : !core_threads_begin() ? "no room to note when a thread ends" : NULL;
    is_ours = !why && core_answer(loads, &in.library, OWN);
    close(in.library);
    if (is_ours) pthread_atfork(before_a_fork, behind_a_fork, in_child);
    if (is_ours && !start_thread()) { is_ours = 0; why = "the collector's own thread can't start"; }
    if (is_ours) { say("stands"); return; }
    if (!has_answered) {
        static uint8_t reason[600];
        u64 length = 0;
        core_reason(reason, sizeof reason - 1, &length);
        reason[length] = 0;
        core_join(refusal, sizeof refusal, "refused ", why ? why : *reason ? (const char *)reason : "it failed without a reason", NULL);
        say(refusal);
    }
    close(link_file);
    link_file = -1;
}
__attribute__((destructor)) static void leaves(void) { if (is_ours) core_gate_ends(); }
