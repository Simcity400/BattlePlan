#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <spawn.h>
#include <fcntl.h>
#include <limits.h>
#include <sys/wait.h>
#include <unistd.h>
extern char **environ;
#endif

#if defined(_WIN32) || defined(__OPTIMIZE__)
#define HOOK
#else
#define HOOK __attribute__((weak))
#endif

int32_t sys_memory_fits(uint64_t bytes);

enum { SILENT, TELLS, TOLD };
static atomic_int state = SILENT;
#ifdef _WIN32
static wchar_t note[32768];
enum { SPARE = 4 << 20 };
static void *spare;
#else
static char shower[PATH_MAX], note[PATH_MAX];
#endif
void app_tells_a_stop(const char *program, const char *path) {
#ifdef _WIN32
    (void)program;
    if (!spare) spare = VirtualAlloc(NULL, SPARE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, note, 32768)) note[0] = 0;
#else
    if (strlen(program) >= sizeof shower) return;
    strcpy(shower, program);
    if (strlen(path) < sizeof note) strcpy(note, path);
#endif
    atomic_store(&state, TELLS);
}

static int remember(const char *text, unsigned length) {
    if (!note[0]) return 0;
#ifdef _WIN32
    HANDLE file = CreateFileW(note, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return 0;
    DWORD sent = 0;
    int done = WriteFile(file, text, length, &sent, NULL) && sent == length;
    CloseHandle(file);
    return done;
#else
    int file = open(note, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (file < 0) return 0;
    int done = write(file, text, length) == (ssize_t)length;
    close(file);
    return done;
#endif
}

#ifdef _WIN32
extern void __blood_trap_arena_out_of_memory(void) __attribute__((weak));
static int was_refused_memory(void) {
    void *callers[16];
    USHORT count = RtlCaptureStackBackTrace(0, 16, callers, NULL);
    for (USHORT at = 0; at < count; at++) {
        DWORD64 base = 0;
        PRUNTIME_FUNCTION own = RtlLookupFunctionEntry((DWORD64)(uintptr_t)callers[at], &base, NULL);
        if (own && base + own->BeginAddress == (DWORD64)(uintptr_t)__blood_trap_arena_out_of_memory) return 1;
    }
    return 0;
}
#else
static int was_refused_memory(void) { return 0; }
#endif
static int has_no_room(void) { return was_refused_memory() || !sys_memory_fits(64 << 20); }
#define ROOM "BattlePlan room\n"
HOOK void blood_restore_abnormal_exit_async(void) {
    if (atomic_load(&state) == TELLS) remember("BattlePlan fault\n", sizeof("BattlePlan fault\n") - 1);
}

#define SENTENCE "BattlePlan stopped unexpectedly, so it closed."
#define NO_ROOM "This computer had no memory left for BattlePlan, so it closed. Close other programs, then start it again."
#ifdef _WIN32
static DWORD WINAPI box(void *is_room) {
    MessageBoxW(NULL, is_room ? L"" NO_ROOM : L"" SENTENCE, L"BattlePlan", MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    return 0;
}
static BOOL CALLBACK hide(HWND window, LPARAM unused) {
    (void)unused;
    DWORD owner = 0;
    GetWindowThreadProcessId(window, &owner);
    if (owner == GetCurrentProcessId() && IsWindowVisible(window)) ShowWindowAsync(window, SW_HIDE);
    return TRUE;
}
static void show(int is_room) {
    if (spare) VirtualFree(spare, 0, MEM_RELEASE);
    EnumWindows(hide, 0);
    HANDLE thread = CreateThread(NULL, 0, box, is_room ? &spare : NULL, 0, NULL);
    if (thread) WaitForSingleObject(thread, INFINITE);
}
static void stand(void) { Sleep(INFINITE); }
#else
static void show(int is_room) {
    static const char said[] = SENTENCE "\n", no_room[] = NO_ROOM "\n";
    if (write(2, is_room ? no_room : said, (is_room ? sizeof no_room : sizeof said) - 1) < 0) { }
    pid_t child;
    char stopped[] = "--has-stopped", full[] = "--had-no-memory", *words[] = {shower, is_room ? full : stopped, NULL};
    int ended;
    if (posix_spawn(&child, shower, NULL, NULL, words, environ) == 0) waitpid(child, &ended, 0);
}
static void stand(void) { for (;;) pause(); }
#endif

HOOK void blood_restore_abnormal_exit(void) {
    int before = TELLS;
    if (atomic_compare_exchange_strong(&state, &before, TOLD)) {
        int is_room = has_no_room();
        if (is_room) remember(ROOM, sizeof ROOM - 1);
        else remember("BattlePlan trap\n", sizeof("BattlePlan trap\n") - 1);
        show(is_room);
    }
    else if (before == TOLD) stand();
}
