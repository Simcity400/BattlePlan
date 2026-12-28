#define _GNU_SOURCE
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/file.h>
#include <sys/types.h>
#include <unistd.h>

uint32_t sys_opened_busy(uint64_t file, uint32_t writing) {
    (void)writing;
    if ((int64_t)file < 0) return 0;
    int fd = (int)file;
    int answer;
    do answer = flock(fd, LOCK_SH | LOCK_NB); while (answer != 0 && errno == EINTR);
    if (answer == 0) {
        (void)flock(fd, LOCK_UN);
        return 0;
    }
    return errno == EWOULDBLOCK ? 1 : 0;
}

uint32_t sys_opened_claim(uint64_t file) { return flock((int)file, LOCK_EX | LOCK_NB) == 0; }

uint64_t sys_opened_path(uint64_t file, uint8_t *to, size_t room) {
    char name[64];
    snprintf(name, sizeof name, "/proc/self/fd/%d", (int)file);
    ssize_t length = readlink(name, (char *)to, room);
    return length <= 0 || (size_t)length >= room ? 0 : (uint64_t)length;
}
