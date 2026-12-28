#include "linux.h"
#include <fcntl.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

void core_progress_of(u64 session, u64 process_start);

enum { FILES = 4 };
static char *paths[FILES], *nexts[FILES];
static char *ready_path, *done_path, *folder;

static char *joined(const char *a, size_t length, const char *b) {
    char *text = core_zeroed(length + strlen(b) + 1);
    if (text) { memcpy(text, a, length); strcpy(text + length, b); }
    return text;
}
static void replace(char **held, char *text) { core_free(*held); *held = text; }

u32 core_native_folder_is(const uint8_t *text, size_t length) {
    replace(&folder, joined((const char *)text, length, "/"));
    replace(&done_path, folder ? joined(folder, length + 1, "bin/collector.done") : NULL);
    return done_path != NULL;
}
u32 core_native_events_at(const uint8_t *ready, size_t ready_length, const uint8_t *done, size_t done_length) {
    replace(&ready_path, joined((const char *)ready, ready_length, ""));
    replace(&done_path, joined((const char *)done, done_length, ""));
    return ready_path && done_path;
}
u32 core_native_session_at(const uint8_t *output, size_t length, u64 id, u64 start) {
    static const char *const names[FILES] = {"/status.json", "/not-continued.json", "/content.json", "/history-requests/detached"};
    for (u32 i = 0; i < FILES; i++) {
        replace(&paths[i], joined((const char *)output, length, names[i]));
        replace(&nexts[i], paths[i] ? joined(paths[i], strlen(paths[i]), ".tmp") : NULL);
        if (!nexts[i]) return 0;
    }
    core_progress_of(id, start);
    return 1;
}
u32 core_has_session(void) { return nexts[FILES - 1] != NULL; }
void core_files_anew(void) {
    for (u32 i = 0; i < FILES; i++) { replace(&paths[i], NULL); replace(&nexts[i], NULL); }
    replace(&ready_path, NULL);
    replace(&done_path, NULL);
    replace(&folder, NULL);
}

static int opened(const char *path, int how) {
    int file;
    do file = open(path, how | O_CLOEXEC, 0666); while (file < 0 && errno == EINTR);
    return file;
}
static u32 write_whole(const char *path, const void *bytes, size_t length) {
    DWORD written = 0;
    int file = opened(path, O_WRONLY | O_CREAT | O_TRUNC);
    if (file < 0) return 0;
    int whole = WriteFile(system_file(file), bytes, (DWORD)length, &written, NULL);
    int why = errno;
    close(file);
    errno = why;
    return (u32)whole;
}
u32 core_file_write(u32 file, const uint8_t *text, size_t length) { return write_whole(nexts[file], text, length) && !rename(nexts[file], paths[file]); }

void core_tell_detached(void) {
    static const char text[] = "history leases released";
    if (!core_has_session()) return;
    char *folder_of = joined(paths[DETACHED_FILE], (size_t)(strrchr(paths[DETACHED_FILE], '/') - paths[DETACHED_FILE]), "");
    if (folder_of) mkdir(folder_of, 0777);
    core_free(folder_of);
    if (!core_file_write(DETACHED_FILE, (const uint8_t *)text, sizeof text - 1)) core_step("history_release_acknowledgement_failed", NULL, errno);
}

static void touch(const char *path) { int file = path ? opened(path, O_WRONLY | O_CREAT) : -1; if (file >= 0) close(file); }
void core_say_ready(void) { touch(ready_path); }
void core_say_done(void) { touch(done_path); }
void core_write_beside(const char *name, const char *text) {
    char *path = folder ? joined(folder, strlen(folder), name) : NULL;
    if (path) write_whole(path, text, strlen(text));
    core_free(path);
}

u32 core_native_open(u32 which, const uint8_t *path, size_t length, u32 empties, u32 adds) {
    char *text = joined((const char *)path, length, "");
    if (!text) return ENOMEM;
    int file = opened(text, O_RDWR | (empties ? O_CREAT | O_TRUNC : 0) | (adds ? O_APPEND : 0));
    u32 refused = file < 0 ? (u32)errno : 0;
    core_free(text);
    if (!refused) core_hold(which, (u64)system_file(file));
    return refused;
}
u32 core_native_claim(const uint8_t *path, size_t length) {
    char *text = joined((const char *)path, length, "");
    struct stat held, named;
    if (!text) return ENOMEM;
    int file = opened(text, O_RDWR | O_CREAT);
    u32 refused = file < 0 || flock(file, LOCK_EX | LOCK_NB) || fstat(file, &held) ? (u32)errno : 0;
    if (!refused && (stat(text, &named) || held.st_dev != named.st_dev || held.st_ino != named.st_ino)) refused = EWOULDBLOCK;
    core_free(text);
    if (!refused) core_hold(OUTPUT, (u64)system_file(file)); else if (file >= 0) close(file);
    return refused;
}
