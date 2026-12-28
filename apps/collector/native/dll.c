#include "ledger.h"
#include "stand.h"
#include "../../../pkg/collector/native/crew.h"
#include <stdio.h>

static DWORD WINAPI one_of_ours(void *run) {
    hooks_ours_begins();
    DWORD code = ((LPTHREAD_START_ROUTINE)run)(NULL);
    hooks_ours_ends();
    return code;
}
HANDLE core_thread(LPTHREAD_START_ROUTINE run) {
    enum { STACK = 16 << 20 };
    if (core_reach(AT_THREAD)) return NULL;
    return CreateThread(NULL, STACK, one_of_ours, (void *)run, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
}

static HANDLE held[HANDLES];
void core_hold(u32 which, u64 handle) { held[which] = (HANDLE)handle; }
u64 core_held(u32 which) { return (u64)held[which]; }
int core_is_held(HANDLE handle) { for (u32 i = 0; i < HANDLES; i++) if (held[i] == handle) return 1; return 0; }
static void let_go(u32 which) {
    HANDLE handle = held[which];
    held[which] = NULL;
    if (!handle) return;
    if (which < OUTPUT) core_let_go(handle); else CloseHandle(handle);
}

typedef struct Hook { u64 words[18]; } Hook;
static Hook hooks[HOOKS];
typedef struct Entry { u64 entry, site; u32 family, marks, duty, kind; } Entry;
const char *core_hook(u32 hook, Entry *entry);
static u32 stands[FAMILIES];
void core_family_stands(u32 family, u32 yes) { stands[family] = yes; }
u32 core_family_is_there(u32 family) { return stands[family]; }
void core_notes_end(void);

static SRWLOCK stays_lock = SRWLOCK_INIT;
static char stays[600];
void core_stay(const uint8_t *text, size_t length) {
    static const char begin[] = "collector stays loaded: ";
    AcquireSRWLockExclusive(&stays_lock);
    if (!*stays) {
        size_t n = length < sizeof stays - sizeof begin ? length : sizeof stays - sizeof begin;
        memcpy(stays, begin, sizeof begin - 1);
        memcpy(stays + sizeof begin - 1, text, n);
        stays[sizeof begin - 1 + n] = 0;
    }
    ReleaseSRWLockExclusive(&stays_lock);
}
static void stay(const char *text) { core_stay((const uint8_t *)text, strlen(text)); }
void core_staying(uint8_t *out, size_t room, u64 *length) {
    AcquireSRWLockExclusive(&stays_lock);
    size_t n = strlen(stays);
    *length = n < room ? n : room;
    memcpy(out, stays, *length);
    ReleaseSRWLockExclusive(&stays_lock);
}

static _Atomic(u32) called_off;
void core_call_off(void) { atomic_store(&called_off, 1); }
u32 core_is_called_off(void) { return atomic_load(&called_off); }

static void write_beside(HMODULE module, const wchar_t *name, const char *text) {
    static wchar_t path[32768];
    DWORD written, length = GetModuleFileNameW(module, path, ARRAYSIZE(path));
    if (!length || length >= ARRAYSIZE(path)) return;
    while (length && path[length - 1] != L'\\') length--;
    int verbatim = length >= 4 && path[0] == L'\\' && path[1] == L'\\' && (path[2] == L'?' || path[2] == L'.') && path[3] == L'\\';
    if (!verbatim) {
        int is_share = length >= 2 && path[0] == L'\\' && path[1] == L'\\';
        size_t skip = is_share ? 2u : 0u, pre = is_share ? 8u : 4u;
        const wchar_t *prefix = is_share ? L"\\\\?\\UNC\\" : L"\\\\?\\";
        if (length - skip + pre + wcslen(name) >= ARRAYSIZE(path)) return;
        memmove(path + pre, path + skip, (length - skip) * sizeof *path);
        memcpy(path, prefix, pre * sizeof *path);
        length = (DWORD)(length - skip + pre);
    }
    if (length + wcslen(name) >= ARRAYSIZE(path)) return;
    wcscpy(path + length, name);
    HANDLE file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return;
    WriteFile(file, text, (DWORD)strlen(text), &written, NULL);
    CloseHandle(file);
}

static u64 session;
void core_session_is(u64 id) { session = id; }
static void tell_plainly(void) {
    static char error[600], text[1200];
    Account account;
    u64 length = 0;
    core_account(&account);
    core_reason((uint8_t *)error, sizeof error - 1, &length);
    for (char *c = error; *c; c++) if (*c < ' ' || *c > '~' || *c == '"' || *c == '\\') *c = '?';
    int n = snprintf(text, sizeof text, "{\"state\":\"%s\",\"session\":%llu,\"drain_complete\":false,\"error\":\"%s\",\"hours\":%llu,\"dropped_frames\":%llu}", *stays ? "pinned" : "detached", session, error, account.written, account.lost);
    core_file_write(STATUS_FILE, (const uint8_t *)text, (size_t)n);
}

#define OWN "the collector's own thread"
static u32 step(u32 (*what)(void *), void *of) {
    if (core_answer((void *)what, of, OWN)) return 1;
    return !atomic_load(&core_gone) && blood_cdylib_last_trap() && core_answer((void *)what, of, OWN);
}
extern u32 core_begin(u64 module, Hook *hooks, size_t count, u64 hook_bytes);
extern u32 core_look_for_unseen(const Hook *hooks, size_t count, u64 module);
extern u32 core_tell(u32 has_ended);
extern u32 core_take_out(Hook *hooks, size_t count, u32 turn);
extern u32 core_write_end(void);
extern u32 core_look_for_quiet(const Hook *hooks, size_t count, u64 module);
extern u32 core_look_for_requests(void);
extern u32 core_spool_is_whole(void);
extern u32 core_keep_last_fields(void);
extern u32 core_release(const Hook *hooks, size_t count);
static u32 begins(void *module) { return core_begin((u64)module, hooks, HOOKS, sizeof *hooks); }
static u32 looks_for_unseen(void *module) { return core_look_for_unseen(hooks, HOOKS, (u64)module); }
static u32 tells(void *ended) { return core_tell(ended != NULL); }
static u32 takes_out(void *turn) { return core_take_out(hooks, HOOKS, (u32)(u64)turn); }
static u32 writes_end(void *unused) { (void)unused; return core_write_end(); }
static u32 looks_for_quiet(void *module) { return core_look_for_quiet(hooks, HOOKS, (u64)module); }
static u32 looks_for_requests(void *unused) { (void)unused; return core_look_for_requests(); }
static u32 spool_is_whole(void *unused) { (void)unused; return core_spool_is_whole(); }
static u32 keeps_last_fields(void *unused) { (void)unused; return core_keep_last_fields(); }
static u32 releases(void *unused) { (void)unused; return core_release(hooks, HOOKS); }

#define QUESTIONS "the recorder's questions"
static HANDLE questions;
static _Atomic(u32) questions_over;
static DWORD WINAPI answer_questions(void *unused) {
    enum { WAITS = 2, SOON = 20, LATER = 100 };
    (void)unused;
    for (u32 looked = 0, no = 0; !atomic_load(&questions_over); WaitOnAddress(&questions_over, &no, sizeof no, looked == WAITS ? SOON : LATER)) {
        looked = core_try(looks_for_requests, NULL, QUESTIONS);
        if (!looked && (core_is_gone() || !core_outlives_trap(QUESTIONS, spool_is_whole))) break;
    }
    return 0;
}
static void begin_questions(void) {
    questions = core_thread(answer_questions);
    if (!questions) core_step("the recorder's questions can't be answered: no thread for them", NULL, -1);
}
static int end_questions(void) {
    if (!questions) return 1;
    atomic_store(&questions_over, 1);
    WakeByAddressAll(&questions_over);
    int is_over = WaitForSingleObject(questions, core_patience()) == WAIT_OBJECT_0;
    CloseHandle(questions);
    questions = NULL;
    return is_over;
}

static void watch_over(HMODULE module) {
    begin_questions();
    core_answer(tells, NULL, OWN);
    core_step("ready", NULL, -1);
    SetEvent(held[READY]);
    for (u64 told = GetTickCount64(), looked = told; WaitForSingleObject(held[DETACH], 20) == WAIT_TIMEOUT && !atomic_load(&core_stopped) && !core_is_called_off();) {
        if (!core_admitted() && GetTickCount64() - looked >= 100) {
            core_answer(looks_for_unseen, module, OWN);
            looked = GetTickCount64();
        }
        if (GetTickCount64() - told < 1000) continue;
        told = GetTickCount64();
        core_answer(tells, NULL, OWN);
    }
}

enum { THE_HOUR, MOST, WORLDS };
static int take_out(u32 turn) {
    int out = step(takes_out, (void *)(u64)turn);
    if (!out) stay("a hook can't be taken out of the game");
    return out;
}

static void still_writing(u64 waiting) {
    enum { TELL_AGAIN = 10000 };
    static u64 told;
    if (!atomic_load(&core_stopped)) core_answer(tells, NULL, OWN);
    if (told && GetTickCount64() - told < TELL_AGAIN) return;
    told = GetTickCount64();
    core_step("still_writing", NULL, (i64)waiting);
}

static u32 is_opened;
void core_recording_opened(void) { is_opened = 1; }
static void finish(HMODULE module) {
    static uint8_t error[600];
    u64 length = 0;
    Account account;
    void core_walk_ends(void);
    core_walk_ends();
    core_phase = P_TEARDOWN;
    core_step("detach_requested", NULL, -1);
    core_step("hourly_restored", NULL, take_out(THE_HOUR));
    for (u64 until = 0; core_unread() && !atomic_load(&core_stopped) && !core_is_called_off(); Sleep(1)) {
        if (!until || core_telling()) until = GetTickCount64() + 1000;
        if (GetTickCount64() >= until) break;
    }
    core_step("final_hour_read", NULL, !core_unread());
    int is_quiet = core_reader_stop();
    if (!core_crew_stop(CREW_READERS)) { is_quiet = 0; stay("a thread that helps to read doesn't end"); }
    core_close();
    core_step("acquisitions_quiet", NULL, -1);
    int all = take_out(MOST);
    all &= take_out(WORLDS);
    core_exceptions_leave();
    core_step(all && !*stays ? "restored" : "restoration_refused", NULL, -1);
    if (!core_spool_finish(still_writing)) { is_quiet = 0; stay("the thread that writes doesn't end"); }
    if (!core_crew_stop(CREW_WRITERS)) { is_quiet = 0; stay("a thread that helps to write doesn't end"); }
    core_account(&account);
    if (account.lost) core_step("unread_hours_lost", NULL, (i64)account.lost);
    if (account.worlds_unread) core_step("unread_worlds_lost", NULL, (i64)account.worlds_unread);
    if (account.worlds_unread && !account.frames) core_stop(FAILED, "the world of the game", "it couldn't be read, so nothing is recorded");
    void core_tell_detached(void);
    if (is_opened || held[RECORDING]) step(writes_end, NULL);
    let_go(RECORDING);
    if (!end_questions()) { is_quiet = 0; stay("the thread that answers the recorder doesn't end"); }
    u32 left = is_quiet ? core_handles_close() : 0;
    if (left) core_step("files_left_open_and_closed", NULL, left);
    if (is_opened && is_quiet) core_tell_detached();
    else if (is_opened) core_step("history_not_released: a thread that may use its files doesn't end", NULL, -1);
    core_step("spool_finished", NULL, -1);
    if (!*stays && !step(looks_for_quiet, module)) stay("nobody could say whether a thread is still in it");
    if (!*stays) core_answer(keeps_last_fields, NULL, OWN);
    if (!*stays && !step(releases, NULL)) stay("what the hooks built can't be taken back");
    if (!*stays) { core_marks_close(); core_notes_end(); }
    core_step(*stays ? "retained" : "released", NULL, -1);

    u32 core_has_session(void);
    core_phase = P_STATUS;
    if (core_has_session() && !step(tells, module)) tell_plainly();
    if (!*stays) core_reader_close();
    if (core_reason(error, sizeof error - 1, &length)) write_beside(module, L"collector.error.txt", (const char *)error);
    if (*stays) write_beside(module, L"collector.resident.txt", stays);
    core_step("done", NULL, -1);
    let_go(OUTPUT); core_witness_close(); let_go(PROGRESS);
    if (held[DONE]) SetEvent(held[DONE]);
    let_go(READY); let_go(DETACH); let_go(DONE);
    if (!*stays) { let_go(NAME); let_go(IDLE); }
}

static DWORD WINAPI run(void *module) {
    core_phase = P_BOOTSTRAP;
    if (core_answer(begins, module, OWN)) {
        core_phase = P_CALLBACK;
        watch_over(module);
    }
    finish(module);
    if (!*stays) FreeLibraryAndExitThread(module, 0);
    return 1;
}

uint8_t core_wide;
BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, LPVOID process_exit) {
    if (reason == DLL_PROCESS_ATTACH) {
        core_wide = IsProcessorFeaturePresent(PF_AVX_INSTRUCTIONS_AVAILABLE) != 0;
        HANDLE thread = CreateThread(NULL, 0, run, module, 0, NULL);
        if (!thread) return FALSE;
        CloseHandle(thread);
    }
    if (reason == DLL_THREAD_DETACH) core_thread_ends();
    if (reason == DLL_PROCESS_DETACH) { if (process_exit) core_gate_ends(); else core_threads_end(); }
    return TRUE;
}
