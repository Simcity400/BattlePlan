#define _POSIX_C_SOURCE 200809L
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

uint32_t sys_file_refusal(const uint8_t *path, size_t length) {
    char *text = malloc(length + 1);
    if (!text) return ENOMEM;
    memcpy(text, path, length);
    text[length] = 0;
    int file;
    do file = open(text, O_RDONLY | O_CLOEXEC);
    while (file < 0 && errno == EINTR);
    int refusal = file < 0 ? errno : 0;
    free(text);
    if (file < 0) return (uint32_t)refusal;
    char bytes[4096];
    ssize_t count = 1;
    while (count && !refusal) {
        count = read(file, bytes, sizeof bytes);
        if (count < 0 && errno != EINTR) refusal = errno;
    }
    close(file);
    return (uint32_t)refusal;
}

uint64_t sys_error_words(uint32_t code, uint8_t *to, size_t room) {
    if (strerror_r((int)code, (char *)to, room)) return 0;
    return strlen((const char *)to);
}

struct sys_listed { uint32_t kind, name; uint64_t length, volume, identity, modified, changed; };
enum { LISTED_FILE, LISTED_FOLDER, LISTED_LINK, LISTED_OTHER, LISTED_NO_TEXT, LISTED_DATED = 256 };

static char *text_of(const uint8_t *path, size_t length) {
    char *text = malloc(length + 1);
    if (!text) return NULL;
    memcpy(text, path, length);
    text[length] = 0;
    return text;
}

static int is_text(const uint8_t *at, size_t length) {
    for (size_t i = 0; i < length;) {
        uint8_t c = at[i];
        size_t more = c < 0x80 ? 0 : c >= 0xc2 && c <= 0xdf ? 1 : (c & 0xf0) == 0xe0 ? 2 : c >= 0xf0 && c <= 0xf4 ? 3 : 4;
        if (more == 4 || more >= length - i) return 0;
        for (size_t n = 1; n <= more; n++) if ((at[i + n] & 0xc0) != 0x80) return 0;
        if ((c == 0xe0 && at[i + 1] < 0xa0) || (c == 0xed && at[i + 1] > 0x9f) || (c == 0xf0 && at[i + 1] < 0x90) || (c == 0xf4 && at[i + 1] > 0x8f)) return 0;
        i += more + 1;
    }
    return 1;
}

static uint64_t date(struct timespec at) { return (uint64_t)at.tv_sec * 1000000000u + (uint64_t)at.tv_nsec; }

uint64_t sys_open_folder(const uint8_t *path, size_t length, uint64_t *told, size_t counted) {
    if (counted < 4) return 0;
    char *text = text_of(path, length);
    if (!text) {
        told[0] = ENOMEM;
        return 0;
    }
    DIR *folder = opendir(text);
    told[0] = folder ? 0 : (uint64_t)errno;
    free(text);
    return (uint64_t)(uintptr_t)folder;
}

uint32_t sys_list_on(uint64_t of, uint64_t volume, uint8_t *to, size_t room, uint64_t *told, size_t counted) {
    DIR *folder = (DIR *)(uintptr_t)of;
    (void)volume;
    if (counted < 4 || room < 1024) return EINVAL;
    told[0] = told[1] = told[2] = told[3] = 0;
    uint64_t used = 0;
    while (used + 512 <= room) {
        errno = 0;
        struct dirent *entry = readdir(folder);
        if (!entry) {
            if (errno) return (uint32_t)errno;
            told[3] = 1;
            break;
        }
        const char *name = entry->d_name;
        if (!strcmp(name, ".") || !strcmp(name, "..")) continue;
        struct stat about;
        if (fstatat(dirfd(folder), name, &about, AT_SYMLINK_NOFOLLOW)) {
            if (errno == ENOENT) continue;
            return (uint32_t)errno;
        }
        size_t bytes = strlen(name);
        if (bytes > 255) return ENAMETOOLONG;
        struct sys_listed row = {LISTED_OTHER, (uint32_t)bytes, 0, 0, 0, 0, 0};
        if (!is_text((const uint8_t *)name, bytes)) row.kind = LISTED_NO_TEXT;
        else if (S_ISREG(about.st_mode)) row = (struct sys_listed){LISTED_FILE | LISTED_DATED, (uint32_t)bytes, (uint64_t)about.st_size, about.st_dev, about.st_ino, date(about.st_mtim), date(about.st_ctim)};
        else if (S_ISDIR(about.st_mode)) row.kind = LISTED_FOLDER;
        else if (S_ISLNK(about.st_mode)) row.kind = LISTED_LINK;
        memcpy(to + used, &row, sizeof row);
        memcpy(to + used + sizeof row, name, bytes);
        uint64_t end = used + sizeof row + bytes;
        used = (end + 7) & ~(uint64_t)7;
        memset(to + end, 0, used - end);
        told[1]++;
    }
    told[0] = used;
    return 0;
}

void sys_shut_folder(uint64_t folder) { closedir((DIR *)(uintptr_t)folder); }

uint32_t sys_file_state(uint64_t file, uint64_t *told, size_t counted) {
    struct stat about;
    if (counted < 7) return EINVAL;
    if (fstat((int)file - 1, &about)) return (uint32_t)errno;
    told[1] = (uint64_t)about.st_size;
    told[2] = about.st_dev;
    told[3] = about.st_ino;
    told[4] = date(about.st_mtim);
    told[5] = date(about.st_ctim);
    told[6] = about.st_nlink;
    return S_ISDIR(about.st_mode) ? EISDIR : 0;
}

uint64_t sys_open_file(const uint8_t *path, size_t length, uint64_t *told, size_t counted) {
    if (counted < 7) return 0;
    char *text = text_of(path, length);
    if (!text) {
        told[0] = ENOMEM;
        return 0;
    }
    int file;
    do file = open(text, O_RDONLY | O_CLOEXEC);
    while (file < 0 && errno == EINTR);
    told[0] = file < 0 ? (uint64_t)errno : 0;
    free(text);
    if (file < 0) return 0;
    told[0] = sys_file_state((uint64_t)file + 1, told, counted);
    if (told[0]) {
        close(file);
        return 0;
    }
    return (uint64_t)file + 1;
}

uint64_t sys_read_on(uint64_t file, uint8_t *to, size_t room) {
    size_t got = 0;
    while (got < room) {
        ssize_t count = read((int)file - 1, to + got, room - got);
        if (count < 0 && errno == EINTR) continue;
        if (count < 0) return UINT64_MAX;
        if (!count) break;
        got += (size_t)count;
    }
    return got;
}

void sys_shut_file(uint64_t file) { close((int)file - 1); }
