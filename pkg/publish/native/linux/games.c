#define _GNU_SOURCE
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define OTHER_FILE 0x10000u
#define LINK_CLOSED (-1)
#define GAME_LEFT (-2)

static char *text_of(const uint8_t *bytes, size_t length) {
    if (!length || memchr(bytes, 0, length)) { errno = EINVAL; return NULL; }
    char *text = malloc(length + 1);
    if (!text) return NULL;
    memcpy(text, bytes, length);
    text[length] = 0;
    return text;
}

struct facts { char state; uint64_t worked, start; };

static int facts_of(uint32_t pid, struct facts *facts) {
    char path[48], text[1024];
    snprintf(path, sizeof path, "/proc/%u/stat", pid);
    int file = open(path, O_RDONLY | O_CLOEXEC);
    if (file < 0) return errno;
    ssize_t length = read(file, text, sizeof text - 1);
    int refusal = length < 0 ? errno : 0;
    close(file);
    if (refusal) return refusal;
    text[length] = 0;
    const char *rest = strrchr(text, ')');
    unsigned long long user = 0, kernel = 0, start = 0;
    if (!rest || sscanf(rest + 1, " %c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %llu %llu %*d %*d %*d %*d %*d %*d %llu", &facts->state, &user, &kernel, &start) != 4) return EIO;
    facts->worked = user + kernel;
    facts->start = start;
    return 0;
}

static ssize_t program_of(uint32_t pid, char *path, size_t room) {
    static const char gone[] = " (deleted)";
    const size_t mark = sizeof gone - 1;
    char name[48];
    struct stat about;
    snprintf(name, sizeof name, "/proc/%u/exe", pid);
    ssize_t length = readlink(name, path, room);
    if (length < 0) return -1;
    if ((size_t)length == room) { errno = ENAMETOOLONG; return -1; }
    if ((size_t)length > mark && !memcmp(path + length - mark, gone, mark) && !stat(name, &about) && !about.st_nlink) length -= (ssize_t)mark;
    return length;
}

int64_t publish_games(const uint8_t *name, size_t length, uint64_t *found, size_t room) {
    DIR *processes = opendir("/proc");
    if (!processes) return -(int64_t)errno;
    int64_t count = 0;
    for (struct dirent *entry; (entry = readdir(processes));) {
        if (!isdigit((unsigned char)entry->d_name[0])) continue;
        char path[4096];
        struct facts facts = {0};
        uint32_t pid = (uint32_t)strtoul(entry->d_name, NULL, 10);
        ssize_t whole = program_of(pid, path, sizeof path);
        if (whole <= (ssize_t)length || path[whole - (ssize_t)length - 1] != '/' || memcmp(path + whole - (ssize_t)length, name, length) || facts_of(pid, &facts)) continue;
        size_t at = (size_t)count++ * 3;
        if (at + 3 > room) continue;
        found[at] = pid;
        found[at + 1] = facts.state == 'T' || facts.state == 't' ? 1 : facts.state == 'Z' || facts.state == 'X' || facts.state == 'x' ? 2 : 0;
        found[at + 2] = facts.start;
    }
    closedir(processes);
    return count;
}

static int process_in(uint64_t handle) { return (int)(uint32_t)(handle >> 32) - 1; }
static int memory_in(uint64_t handle) { return (int)(uint32_t)handle - 1; }

static int has_ended(int process) {
    struct pollfd end = {.fd = process, .events = POLLIN};
    int answer;
    do answer = poll(&end, 1, 0); while (answer < 0 && errno == EINTR);
    return answer == 1;
}

uint32_t publish_process_open(uint32_t pid, uint64_t *handle, uint64_t *start, uint8_t *path, size_t room, uint64_t *length) {
    *handle = *start = *length = 0;
    int process = (int)syscall(SYS_pidfd_open, (pid_t)pid, 0);
    if (process < 0) return (uint32_t)errno;
    struct facts facts = {0};
    int refusal = facts_of(pid, &facts);
    ssize_t count = refusal ? 0 : program_of(pid, (char *)path, room);
    if (count < 0) refusal = errno;
    char name[48];
    snprintf(name, sizeof name, "/proc/%u/mem", pid);
    int memory = refusal ? -1 : open(name, O_RDONLY | O_CLOEXEC);
    if (!refusal && has_ended(process)) refusal = ESRCH;
    if (refusal) {
        if (memory >= 0) close(memory);
        close(process);
        return (uint32_t)refusal;
    }
    *handle = (uint64_t)(uint32_t)(process + 1) << 32 | (uint32_t)(memory + 1);
    *start = facts.start;
    *length = (uint64_t)count;
    return 0;
}

void publish_process_close(uint64_t handle) {
    if (memory_in(handle) >= 0) close(memory_in(handle));
    if (process_in(handle) >= 0) close(process_in(handle));
}

uint32_t publish_process_ended(uint64_t handle) { return has_ended(process_in(handle)); }

uint32_t publish_process_read(uint64_t handle, uint64_t address, uint8_t *to, size_t length) {
    size_t done = 0;
    while (done < length) {
        ssize_t count = pread(memory_in(handle), to + done, length - done, (off_t)(address + done));
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return 0;
        done += (size_t)count;
    }
    return 1;
}

uint32_t publish_process_work(uint32_t pid, uint64_t start, uint64_t *work) {
    struct facts facts = {0};
    char path[48], line[128];
    if (facts_of(pid, &facts) || facts.start != start) return 0;
    snprintf(path, sizeof path, "/proc/%u/io", pid);
    FILE *file = fopen(path, "re");
    if (!file) return 0;
    unsigned long long number;
    int told = 0;
    while (fgets(line, sizeof line, file)) {
        if (sscanf(line, "rchar: %llu", &number) == 1) { work[1] = number; told |= 1; }
        if (sscanf(line, "wchar: %llu", &number) == 1) { work[2] = number; told |= 2; }
    }
    fclose(file);
    work[0] = facts.worked;
    return told == 3;
}

/* /proc/PID/stat counts ticks since boot, files use nanoseconds since the epoch. */
uint64_t publish_start_stamp(uint64_t ticks) {
    struct timespec now, up;
    long rate = sysconf(_SC_CLK_TCK);
    if (rate <= 0 || clock_gettime(CLOCK_REALTIME, &now) || clock_gettime(CLOCK_BOOTTIME, &up)) return 0;
    uint64_t second = 1000000000;
    uint64_t boot = (uint64_t)(now.tv_sec - up.tv_sec) * second + now.tv_nsec - up.tv_nsec;
    return boot + ticks / rate * second + ticks % rate * second / rate;
}

uint32_t publish_local_clock(uint64_t ticks, uint16_t *clock) {
    struct tm local;
    uint64_t stamp = publish_start_stamp(ticks);
    if (!stamp) return 0;
    time_t at = (time_t)(stamp / 1000000000);
    tzset();
    if (!localtime_r(&at, &local)) return 0;
    clock[0] = (uint16_t)local.tm_hour;
    clock[1] = (uint16_t)local.tm_min;
    return 1;
}

uint32_t publish_event_place(const uint8_t *path, size_t length) {
    char *text = text_of(path, length);
    if (!text) return (uint32_t)errno;
    char *end = strrchr(text, '/');
    struct stat about;
    uint32_t refusal = 0;
    if (text[0] != '/' || end == text) refusal = EINVAL;
    else {
        *end = 0;
        if (stat(text, &about)) refusal = (uint32_t)errno;
        else if (!S_ISDIR(about.st_mode)) refusal = ENOTDIR;
    }
    free(text);
    return refusal;
}

uint32_t publish_event_set(const uint8_t *path, size_t length) {
    char *text = text_of(path, length);
    int file = -1;
    if (text) do file = open(text, O_WRONLY | O_CREAT | O_CLOEXEC, 0666); while (file < 0 && errno == EINTR);
    uint32_t refusal = file < 0 ? (uint32_t)errno : 0;
    if (file >= 0) close(file);
    free(text);
    return refusal;
}

uint32_t publish_event_is_set(const uint8_t *path, size_t length, uint32_t *is_set) {
    char *text = text_of(path, length);
    struct stat about;
    int answer = text ? lstat(text, &about) : -1;
    uint32_t refusal = answer ? (uint32_t)errno : 0;
    free(text);
    *is_set = !answer;
    return refusal == ENOENT || refusal == ENOTDIR ? 0 : refusal;
}

uint32_t publish_claim(const uint8_t *name, size_t length, int32_t *held) {
    struct sockaddr_un place = {.sun_family = AF_UNIX};
    int before = snprintf(place.sun_path + 1, sizeof place.sun_path - 1, "battleplan.%u.", (unsigned)geteuid());
    *held = -1;
    if (length > sizeof place.sun_path - 1 - (size_t)before) return ENAMETOOLONG;
    memcpy(place.sun_path + 1 + before, name, length);
    int own = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (own < 0) return (uint32_t)errno;
    if (bind(own, (struct sockaddr *)&place, (socklen_t)(offsetof(struct sockaddr_un, sun_path) + 1 + (size_t)before + length)) == 0) { *held = own; return 0; }
    int refusal = errno;
    close(own);
    return refusal == EADDRINUSE ? 0 : (uint32_t)refusal;
}

void publish_file_close(int32_t file) { if (file >= 0) close(file); }

int32_t publish_file_lift(int32_t file) {
    int lifted = fcntl(file, F_DUPFD_CLOEXEC, 3);
    return lifted < 0 ? -errno : lifted;
}

uint32_t publish_link_make(int32_t *ends) {
    int made[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, made)) return (uint32_t)errno;
    uint32_t refusal = 0;
    for (int i = 0; i < 2; i++) {
        ends[i] = refusal ? -1 : publish_file_lift(made[i]);
        if (ends[i] < 0 && !refusal) { refusal = (uint32_t)-ends[i]; ends[i] = -1; }
        close(made[i]);
    }
    if (refusal) publish_file_close(ends[0]);
    return refusal;
}

uint32_t publish_link_say(int32_t link, const uint8_t *text, size_t length) {
    ssize_t sent;
    do sent = send(link, text, length, MSG_NOSIGNAL | MSG_DONTWAIT); while (sent < 0 && errno == EINTR);
    return sent < 0 ? (uint32_t)errno : 0;
}

int64_t publish_link_hear(int32_t process, int32_t link, int32_t milliseconds, uint8_t *text, size_t room) {
    struct pollfd ends[2] = {{.fd = link, .events = POLLIN}, {.fd = process, .events = POLLIN}};
    if (poll(ends, 2, milliseconds) <= 0) return 0;
    if (ends[0].revents) {
        ssize_t length = recv(link, text, room, MSG_DONTWAIT);
        if (length > 0) return length;
        return length == 0 || (errno != EAGAIN && errno != EINTR) ? LINK_CLOSED : 0;
    }
    return ends[1].revents ? GAME_LEFT : 0;
}

void publish_game_reap(uint32_t pid) {
    pid_t answer;
    do answer = waitpid((pid_t)pid, NULL, WNOHANG); while (answer < 0 && errno == EINTR);
}

static char **list_of(const uint8_t *joined, size_t length) {
    size_t count = 0;
    for (size_t i = 0; i < length; i++) count += !joined[i];
    char **list = malloc((count + 1) * sizeof *list + length);
    if (!list) return NULL;
    char *text = (char *)(list + count + 1), **next = list;
    memcpy(text, joined, length);
    for (size_t i = 0, from = 0; i < length; i++) if (!text[i]) { *next++ = text + from; from = i + 1; }
    *next = NULL;
    return list;
}

static int spawn(pid_t *child, const char *program, const char *folder, char **words, char **variables, int link, int library) {
    posix_spawn_file_actions_t files;
    posix_spawnattr_t with;
    sigset_t none, usual;
    sigemptyset(&none);
    sigemptyset(&usual);
    const int ours[] = {SIGPIPE, SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGCHLD};
    for (size_t i = 0; i < sizeof ours / sizeof *ours; i++) sigaddset(&usual, ours[i]);
    int refusal = posix_spawn_file_actions_init(&files);
    if (refusal) return refusal;
    if ((refusal = posix_spawnattr_init(&with))) { posix_spawn_file_actions_destroy(&files); return refusal; }
    if (!refusal) refusal = posix_spawn_file_actions_addopen(&files, 0, "/dev/null", O_RDONLY, 0);
    if (!refusal) refusal = posix_spawn_file_actions_addopen(&files, 1, "/dev/null", O_WRONLY, 0);
    if (!refusal) refusal = posix_spawn_file_actions_addopen(&files, 2, "/dev/null", O_WRONLY, 0);
    if (!refusal) refusal = posix_spawn_file_actions_adddup2(&files, link, link);
    if (!refusal) refusal = posix_spawn_file_actions_adddup2(&files, library, library);
    if (!refusal) refusal = posix_spawn_file_actions_addchdir_np(&files, folder);
    if (!refusal) refusal = posix_spawnattr_setpgroup(&with, 0);
    if (!refusal) refusal = posix_spawnattr_setsigmask(&with, &none);
    if (!refusal) refusal = posix_spawnattr_setsigdefault(&with, &usual);
    if (!refusal) refusal = posix_spawnattr_setflags(&with, POSIX_SPAWN_SETPGROUP | POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
    if (!refusal) refusal = posix_spawn(child, program, &files, &with, words, variables);
    posix_spawnattr_destroy(&with);
    posix_spawn_file_actions_destroy(&files);
    return refusal;
}

uint32_t publish_game_start(const uint8_t *program, size_t program_length, const uint8_t *folder, size_t folder_length, const uint8_t *words, size_t words_length,
    const uint8_t *variables, size_t variables_length, int32_t link, int32_t library, uint32_t *pid, uint64_t *start, int32_t *process) {
    *process = -1;
    char *path = text_of(program, program_length), *place = path ? text_of(folder, folder_length) : NULL;
    char **told = place ? list_of(words, words_length) : NULL, **set = told ? list_of(variables, variables_length) : NULL;
    int file = set ? open(path, O_RDONLY | O_CLOEXEC) : -1;
    uint32_t refusal = file < 0 ? (uint32_t)errno : 0;
    struct stat meant, runs;
    if (!refusal && fstat(file, &meant)) refusal = (uint32_t)errno;
    pid_t child = 0;
    if (!refusal) refusal = (uint32_t)spawn(&child, path, place, told, set, link, library);
    if (!refusal) {
        char name[48];
        struct facts facts = {0};
        snprintf(name, sizeof name, "/proc/%u/exe", (unsigned)child);
        if (stat(name, &runs)) refusal = (uint32_t)errno;
        else if (runs.st_dev != meant.st_dev || runs.st_ino != meant.st_ino) refusal = OTHER_FILE;
        else refusal = (uint32_t)facts_of((uint32_t)child, &facts);
        if (!refusal && (*process = (int)syscall(SYS_pidfd_open, child, 0)) < 0) refusal = (uint32_t)errno;
        if (refusal) {
            kill(child, SIGKILL);
            while (waitpid(child, NULL, 0) < 0 && errno == EINTR) {}
        } else {
            *pid = (uint32_t)child;
            *start = facts.start;
        }
    }
    if (file >= 0) close(file);
    free(set);
    free(told);
    free(place);
    free(path);
    return refusal;
}
