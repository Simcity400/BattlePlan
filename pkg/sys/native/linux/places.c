#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

#define NOT_CONFIRMED (1ull << 32)

static char *text_of(const uint8_t *path, size_t length) {
    if (!length || memchr(path, 0, length)) { errno = EINVAL; return NULL; }
    char *text = malloc(length + 1);
    if (!text) return NULL;
    memcpy(text, path, length);
    text[length] = 0;
    return text;
}

int32_t sys_place_can_add_file(const uint8_t *path, size_t length) {
    char *folder = text_of(path, length);
    if (!folder) return 0;
    int allowed = faccessat(AT_FDCWD, folder, W_OK | X_OK, AT_EACCESS) == 0;
    free(folder);
    return allowed;
}

uint64_t sys_file_nonce(void) {
    uint64_t nonce;
    return getentropy(&nonce, sizeof(nonce)) == 0 ? nonce : 0;
}

int32_t sys_move_leaf(int32_t from_dir, int32_t to_dir, const uint8_t *leaf, size_t length) {
    char *name = text_of(leaf, length);
    if (!name) return 0;
    int moved = !strchr(name, '/') && strcmp(name, ".") && strcmp(name, "..")
             && renameat2(from_dir, name, to_dir, name, RENAME_NOREPLACE) == 0;
    free(name);
    return moved;
}

static int open_folder_of(const char *path) {
    const char *end = strrchr(path, '/');
    char *folder = !end ? strdup(".") : end == path ? strdup("/") : strndup(path, (size_t)(end - path));
    if (!folder) return -1;
    int held = open(folder, O_RDONLY | O_CLOEXEC);
    int refusal = errno;
    free(folder);
    errno = refusal;
    return held;
}

static int flush_contents(const char *path) {
    int file = open(path, O_RDONLY | O_CLOEXEC);
    int answer = file < 0 ? -1 : fsync(file), refusal = errno;
    if (file >= 0) close(file);
    errno = refusal;
    return answer;
}

static uint64_t rename_in_folders(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length, unsigned flags, int flushes, int waits) {
    char *source = text_of(from, from_length), *target = source ? text_of(to, to_length) : NULL;
    int to_folder = target ? open_folder_of(target) : -1, from_folder = to_folder >= 0 ? open_folder_of(source) : -1;
    uint64_t answer = 0;
    if (from_folder < 0 || (flushes && flush_contents(source) != 0) || renameat2(AT_FDCWD, source, AT_FDCWD, target, flags) != 0) answer = (uint64_t)errno;
    else if (waits && (fsync(to_folder) != 0 || fsync(from_folder) != 0)) answer = NOT_CONFIRMED | (uint64_t)errno;
    if (to_folder >= 0) close(to_folder);
    if (from_folder >= 0) close(from_folder);
    free(source);
    free(target);
    return answer;
}

uint64_t sys_place_replace(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return rename_in_folders(from, from_length, to, to_length, 0, 1, 1); }
uint64_t sys_place_replace_in_turn(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return rename_in_folders(from, from_length, to, to_length, 0, 1, 0); }
uint64_t sys_place_exchange(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return rename_in_folders(from, from_length, to, to_length, RENAME_EXCHANGE, 1, 1); }

int32_t sys_place_no_writers(const uint8_t *path, size_t length) {
    char *name = text_of(path, length);
    int file = name ? open(name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK) : -1;
    free(name);
    if (file < 0) return 0;
    int quiet = fcntl(file, F_SETSIG, SIGURG) == 0 && fcntl(file, F_SETLEASE, F_RDLCK) == 0;
    close(file);
    return quiet;
}

uint64_t sys_place_rename_new(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return rename_in_folders(from, from_length, to, to_length, RENAME_NOREPLACE, 0, 1); }

uint64_t sys_place_sync(const uint8_t *path, size_t length) {
    char *target = text_of(path, length);
    int folder = target ? open_folder_of(target) : -1, file = folder >= 0 ? open(target, O_WRONLY | O_CLOEXEC) : -1;
    uint64_t answer = file < 0 || fsync(file) != 0 || fsync(folder) != 0 ? (uint64_t)errno : 0;
    if (file >= 0) close(file);
    if (folder >= 0) close(folder);
    free(target);
    return answer;
}

uint64_t sys_place_sync_name(const uint8_t *path, size_t length) {
    char *target = text_of(path, length);
    int folder = target ? open_folder_of(target) : -1;
    uint64_t answer = folder < 0 || fsync(folder) != 0 ? (uint64_t)errno : 0;
    if (folder >= 0) close(folder);
    free(target);
    return answer;
}

uint64_t sys_place_open(const uint8_t *path, size_t length, uint32_t alone, uint64_t *held) {
    struct stat own;
    char *target = text_of(path, length);
    int file = target ? open(target, O_RDONLY | O_CLOEXEC | (alone ? O_NOFOLLOW | O_NONBLOCK : 0)) : -1;
    uint64_t answer = file < 0 ? (uint64_t)errno : 0;
    if (file >= 0 && alone) {
        if (fstat(file, &own) != 0) answer = (uint64_t)errno;
        else if (!S_ISREG(own.st_mode)) answer = EINVAL;
        else if (flock(file, LOCK_EX | LOCK_NB) != 0) answer = (uint64_t)errno;
        if (answer) { close(file); file = -1; }
    }
    free(target);
    *held = (uint64_t)(int64_t)file;
    return answer;
}

void sys_place_close(uint64_t held) { close((int)held); }

uint64_t sys_place_rename_held(uint64_t held, const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) {
    struct stat own, named;
    char *source = text_of(from, from_length);
    if (!source || fstat((int)held, &own) != 0 || stat(source, &named) != 0) {
        uint64_t answer = (uint64_t)errno;
        free(source);
        return answer;
    }
    free(source);
    if (own.st_dev != named.st_dev || own.st_ino != named.st_ino) return EBUSY;
    return sys_place_rename_new(from, from_length, to, to_length);
}

uint64_t sys_place_delete_held(uint64_t held, const uint8_t *path, size_t length) {
    struct stat own, named;
    char *target = text_of(path, length);
    int folder = target ? open_folder_of(target) : -1;
    uint64_t answer = 0;
    if (folder < 0 || fstat((int)held, &own) != 0 || lstat(target, &named) != 0) answer = (uint64_t)errno;
    else if (own.st_dev != named.st_dev || own.st_ino != named.st_ino) answer = EBUSY;
    else if (unlink(target) != 0 || fsync(folder) != 0) answer = (uint64_t)errno;
    if (folder >= 0) close(folder);
    close((int)held);
    free(target);
    return answer;
}

uint64_t sys_place_hide(const uint8_t *path, size_t length) {
    (void)path;
    (void)length;
    return 0;
}

uint64_t sys_place_lock_open(const uint8_t *path, size_t length, uint32_t hidden, uint64_t *held) {
    (void)hidden;
    char *target = text_of(path, length);
    int file = target ? open(target, O_RDWR | O_CREAT | O_CLOEXEC, 0666) : -1;
    uint64_t answer = file < 0 ? (uint64_t)errno : 0;
    free(target);
    *held = (uint64_t)(int64_t)file;
    return answer;
}

uint32_t sys_place_lock_take(uint64_t held, uint32_t waits, uint32_t *taken) {
    int answer;
    do answer = flock((int)held, LOCK_EX | (waits ? 0 : LOCK_NB)); while (answer != 0 && errno == EINTR);
    *taken = answer == 0;
    return answer == 0 || (!waits && errno == EWOULDBLOCK) ? 0 : (uint32_t)errno;
}

static _Atomic uint64_t staged;
uint64_t sys_place_stage_number(void) { return atomic_fetch_add(&staged, 1); }
uint32_t sys_place_process(void) { return (uint32_t)getpid(); }
