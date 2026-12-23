/* Coming and going: DllMain, our own threads, and the one that attaches, watches and detaches.
 *
 * On that thread Blood works in steps, one call each, and what a later step needs lies here in C. So a trap costs
 * one step and never the way out: hours go on being counted as lost, the recording gets its end, the replay folder
 * is free again, and the recorder hears that it is done. */
#include "ledger.h"
#include <stdio.h>

/* The size is only reserved; without the flag Windows would commit it. Started here, in this image, so that
 * the last look before unloading finds a thread that is still running. */
HANDLE core_thread(LPTHREAD_START_ROUTINE run) {
    enum { STACK = 16 << 20 };
    if (core_reach(AT_THREAD)) return NULL;
    return CreateThread(NULL, STACK, run, NULL, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
}

/* The handles of the session, each from the moment Blood has it. */
static HANDLE held[HANDLES];
void core_hold(u32 which, u64 handle) { held[which] = (HANDLE)handle; }
u64 core_held(u32 which) { return (u64)held[which]; }
static void let_go(u32 which) {
    HANDLE handle = held[which];
    held[which] = NULL;
    if (handle) CloseHandle(handle);
}

/* As in `hook/hook.blood`: one for each line of hooks.def. */
typedef struct Hook { u64 words[15]; } Hook;
static Hook hooks[HOOKS];
typedef struct Entry { u64 entry, stub, stub_end, site; u32 family, marks, duty, kind; } Entry;
const char *core_hook(u32 hook, Entry *entry);
/* The families whose hooks were built, and which may stand in the game. */
static u32 stands[FAMILIES];
void core_family_stands(u32 family, u32 yes) { stands[family] = yes; }
u32 core_family_is_there(u32 family) { return stands[family]; }

/* Why the DLL can't go. The first reason wins. */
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

/* The recording is over for a reason that is no failure: the campaign can't go on in this file. */
static _Atomic(u32) called_off;
void core_call_off(void) { atomic_store(&called_off, 1); }
u32 core_is_called_off(void) { return atomic_load(&called_off); }

static void write_beside(HMODULE module, const wchar_t *name, const char *text) {
    static wchar_t path[32768];
    DWORD written, length = GetModuleFileNameW(module, path, ARRAYSIZE(path));
    while (length && path[length - 1] != L'\\') length--;
    if (length + wcslen(name) >= ARRAYSIZE(path)) return;
    wcscpy(path + length, name);
    HANDLE file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return;
    WriteFile(file, text, (DWORD)strlen(text), &written, NULL);
    CloseHandle(file);
}

static u64 session;
void core_session_is(u64 id) { session = id; }
/* When Blood can't tell how it ended. A sign that JSON would have to escape becomes a question mark. */
static void tell_plainly(void) {
    static char error[600], text[1200];
    Account account;
    u64 length = 0;
    core_account(&account);
    core_reason((uint8_t *)error, sizeof error - 1, &length);
    for (char *c = error; *c; c++) if (*c < ' ' || *c > '~' || *c == '"' || *c == '\\') *c = '?';
    int n = snprintf(text, sizeof text, "{\"state\":\"%s\",\"session\":%llu,\"drain_complete\":false,\"error\":\"%s\",\"hours\":%llu,\"hours_lost\":%llu}", *stays ? "pinned" : "detached", session, error, account.ended, account.lost);
    core_file_write(STATUS_FILE, (const uint8_t *)text, (size_t)n);
}

#define OWN "the collector's own thread"
/* On the way out a step that trapped has a second try: memory may have been refused for a moment. */
static u32 step(u32 (*what)(void *), void *of) {
    if (core_answer((void *)what, of, OWN)) return 1;
    return !atomic_load(&core_gone) && blood_cdylib_last_trap() && core_answer((void *)what, of, OWN);
}
extern u32 core_begin(u64 module, Hook *hooks, size_t count, u64 hook_bytes);
extern u32 core_look_for_unseen(const Hook *hooks, size_t count, u64 module);
extern u32 core_tell(u32 has_ended);
extern u32 core_take_out(Hook *hooks, size_t count, u32 family);
extern u32 core_write_end(void);
extern u32 core_look_for_quiet(const Hook *hooks, size_t count, u64 module);
extern u32 core_release(const Hook *hooks, size_t count);
static u32 begins(void *module) { return core_begin((u64)module, hooks, HOOKS, sizeof *hooks); }
static u32 looks_for_unseen(void *module) { return core_look_for_unseen(hooks, HOOKS, (u64)module); }
static u32 tells(void *ended) { return core_tell(ended != NULL); }
static u32 takes_out(void *family) { return core_take_out(hooks, HOOKS, (u32)(u64)family); }
static u32 writes_end(void *unused) { (void)unused; return core_write_end(); }
static u32 looks_for_quiet(void *module) { return core_look_for_quiet(hooks, HOOKS, (u64)module); }
static u32 releases(void *unused) { (void)unused; return core_release(hooks, HOOKS); }

/* Until the recorder calls us off or the recording has to stop. */
static void watch_over(HMODULE module) {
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

static int has_duty(u32 family, u32 duty) {
    Entry entry;
    for (u32 i = 0; i < HOOKS; i++) { core_hook(i, &entry); if (entry.family == family && entry.duty == duty) return 1; }
    return 0;
}
static int take_out(u32 family) {
    int out = !stands[family] || step(takes_out, (void *)(u64)family);
    if (!out) stay("a hook can't be taken out of the game");
    return out;
}

/* The way out, from wherever the session got to. The hourly hook goes first, so no hour begins that we would
 * count; the others follow once nothing reads any more, and those that see the game throw a world away go last. What was
 * recorded is finished before anybody asks whether the DLL may go, so a call that never ends can cost the unloading, never
 * the recording. */
static void finish(HMODULE module) {
    static uint8_t error[600];
    u64 length = 0;
    Account account;
    core_phase = P_TEARDOWN;
    core_step("detach_requested", NULL, -1);
    core_step("hourly_restored", NULL, take_out(FAMILY_hours));
    /* The hour that ended last may still wait for its boundary. */
    for (u64 until = GetTickCount64() + 1000; core_unread() && !atomic_load(&core_stopped) && !core_is_called_off() && GetTickCount64() < until;) Sleep(1);
    core_step("final_hour_read", NULL, !core_unread());
    core_reader_stop();
    core_close();
    core_step("acquisitions_quiet", NULL, -1);
    int all = 1;
    for (u32 last = 0; last < 2; last++) for (u32 family = FAMILIES; family-- > 0;) if (family != FAMILY_hours && has_duty(family, VOIDS) == (int)last) all &= take_out(family);
    core_exceptions_leave();
    core_step(all && !*stays ? "restored" : "restoration_refused", NULL, -1);
    core_spool_finish();
    core_account(&account);
    if (account.lost) core_step("unread_hours_lost", NULL, (i64)account.lost);
    if (held[RECORDING]) step(writes_end, NULL);
    let_go(RECORDING);
    core_step("spool_finished", NULL, -1);
    if (!*stays && !step(looks_for_quiet, module)) stay("nobody could say whether a thread is still in it");
    if (!*stays && !step(releases, NULL)) stay("what the hooks built can't be taken back");
    if (!*stays) { core_reader_close(); core_marks_close(); }
    core_step(*stays ? "retained" : "released", NULL, -1);

    u32 core_has_session(void);
    core_phase = P_STATUS;
    if (core_has_session() && !step(tells, module)) tell_plainly();
    if (core_reason(error, sizeof error - 1, &length)) write_beside(module, L"collector.error.txt", (const char *)error);
    if (*stays) write_beside(module, L"collector.resident.txt", stays);
    core_step("done", NULL, -1);
    /* `done` comes after the output lock, because the recorder takes the folder over then. A collector that stays
     * keeps its name, so no second one comes in beside it, and the event that a late call may still set. */
    let_go(OUTPUT); let_go(WITNESS); let_go(DETAIL); let_go(PROGRESS);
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
    /* Returning would lead into freed memory. */
    if (!*stays) FreeLibraryAndExitThread(module, 0);
    return 1;
}

/* Whether the processor and Windows keep 256-bit registers (stubs.S). */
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
