// What the user is told when the program ends by itself: an overflow, a place that isn't there, memory that has run out. Nothing in Blood runs any more then, and a program without a console
// has nobody who reads its last words, so without this the window is simply gone.
//
// The runtime calls the hooks below on the failing thread. After a trap a short note is left for the next start, and then a box says it at once: a window that vanishes without a word looks like a
// fault of the system, and while the box stands the other threads finish what they write. After a fault of the system (`_async`) nothing but the note is safe.
//
// On Linux the library that comes ready made with the compiler holds both hooks as well, and strong: a test, or a program that is built without optimisation, takes that library and could not be linked
// beside ours. There ours give way. A finished program is linked as a whole, where the compiler's own are weak: ours have to be strong in it, or it could end without a word.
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

enum { SILENT, TELLS, TOLD };
static atomic_int state = SILENT;
#ifdef _WIN32
static wchar_t note[32768]; // Maximum NT path including the terminator.
#else
static char shower[PATH_MAX], note[PATH_MAX];
#endif
// On Linux `program`, called with `--has-stopped`, shows the box: SDL's locks may be held by the thread that has stopped, so nothing of it can be called here.
void app_tells_a_stop(const char *program, const char *path) {
#ifdef _WIN32
    (void)program;
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, note, 32768)) note[0] = 0;
#else
    if (strlen(program) >= sizeof shower) return;
    strcpy(shower, program);
    if (strlen(path) < sizeof note) strcpy(note, path);
#endif
    atomic_store(&state, TELLS);
}

// Prepare the name before any failure. No allocator, lock, formatting or Blood callback here.
// Create exclusively: even a link at this name must never redirect a write into a document.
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

HOOK void blood_restore_abnormal_exit_async(void) {
    if (atomic_load(&state) == TELLS) remember("BattlePlan fault\n", sizeof("BattlePlan fault\n") - 1);
}

#define SENTENCE "BattlePlan stopped unexpectedly, so it closed."
#ifdef _WIN32
static DWORD WINAPI box(void *unused) {
    (void)unused;
    MessageBoxW(NULL, L"" SENTENCE, L"BattlePlan", MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    return 0;
}
// On a thread of its own: a box on the thread of a window would hand that window its messages, and run Blood once more.
static void show(void) {
    HANDLE thread = CreateThread(NULL, 0, box, NULL, 0, NULL);
    if (thread) WaitForSingleObject(thread, INFINITE);
}
static void stand(void) { Sleep(INFINITE); }
#else
static void show(void) {
    static const char said[] = SENTENCE "\n";
    if (write(2, said, sizeof said - 1) < 0) { }
    pid_t child;
    char word[] = "--has-stopped", *words[] = {shower, word, NULL};
    int ended;
    if (posix_spawn(&child, shower, NULL, NULL, words, environ) == 0) waitpid(child, &ended, 0);
}
static void stand(void) { for (;;) pause(); }
#endif

HOOK void blood_restore_abnormal_exit(void) {
    int before = TELLS;
    if (atomic_compare_exchange_strong(&state, &before, TOLD)) {
        remember("BattlePlan trap\n", sizeof("BattlePlan trap\n") - 1); // First: whoever ends the program instead of reading the box still finds it.
        show();
    }
    else if (before == TOLD) stand(); // Another thread has stopped as well. It would end the process under the reader's eyes.
}
