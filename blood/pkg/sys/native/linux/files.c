#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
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
