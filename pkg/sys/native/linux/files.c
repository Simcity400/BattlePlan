#define _DEFAULT_SOURCE
#define _POSIX_C_SOURCE 200809L
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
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

void sys_file_stands_back(uint64_t file) { (void)file; }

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

// Which drive a path lies on, without asking the drive: `record.drives` keeps whoever draws or closes away from one that may go or stop answering.
enum { DRIVE_OTHER, DRIVE_KEPT, DRIVE_LOOSE, DRIVE_SHARED };
struct mount { uint32_t kind; size_t length; char *place; };
static pthread_mutex_t mounts_lock = PTHREAD_MUTEX_INITIALIZER;
static struct mount *mounts;
static size_t mounts_held;
static uint64_t mounts_read;

static int is_named(const char *name, const char *const *names) {
    for (; *names; names++)
        if (!strcmp(name, *names)) return 1;
    return 0;
}

static uint32_t kind_of_mount(const char *type, const char *device) {
    static const char *const shared[] = {"nfs", "nfs4", "cifs", "smb3", "smbfs", "ncpfs", "coda", "afs", "ceph", "9p", "glusterfs", "lustre", "davfs", "autofs", "fuse.sshfs", "fuse.rclone", "fuse.davfs2", NULL};
    static const char *const loose[] = {"iso9660", "udf", NULL};
    static const char *const within[] = {"tmpfs", "ramfs", "rootfs", "overlay", "aufs", "btrfs", "zfs", "bcachefs", "proc", "sysfs", "devtmpfs", "devpts", "mqueue", "hugetlbfs", "cgroup", "cgroup2", "securityfs", "debugfs", "tracefs", "configfs", "bpf", "pstore", "efivarfs", "fusectl", "binfmt_misc", "nsfs", "squashfs", NULL};
    if (is_named(type, shared)) return DRIVE_SHARED;
    if (is_named(type, loose)) return DRIVE_LOOSE;
    if (!strncmp(device, "0:", 2)) return is_named(type, within) ? DRIVE_KEPT : DRIVE_OTHER;
    // A part of a disk has the answer one folder up.
    static const char *const at[] = {"/sys/dev/block/%s/removable", "/sys/dev/block/%s/../removable"};
    for (int way = 0; way < 2; way++) {
        char path[128], answer = 0;
        snprintf(path, sizeof path, at[way], device);
        int file = open(path, O_RDONLY | O_CLOEXEC);
        if (file < 0) continue;
        ssize_t got = read(file, &answer, 1);
        close(file);
        if (got == 1) return answer == '1' ? DRIVE_LOOSE : DRIVE_KEPT;
    }
    return DRIVE_KEPT;
}

// The system's own list, read again after a second. It writes a space in a name as \040.
static void read_mounts(void) {
    struct timespec clock;
    clock_gettime(CLOCK_MONOTONIC, &clock);
    uint64_t now = (uint64_t)clock.tv_sec * 1000 + (uint64_t)clock.tv_nsec / 1000000 + 1;
    if (mounts_read && now - mounts_read < 1000) return;
    FILE *list = fopen("/proc/self/mountinfo", "re");
    if (!list) return;
    for (size_t i = 0; i < mounts_held; i++) free(mounts[i].place);
    mounts_held = 0;
    mounts_read = now;
    char *line = NULL;
    size_t room = 0;
    while (getline(&line, &room, list) > 0) {
        char *rest = line, *word, *device = NULL, *place = NULL, *type = NULL;
        for (int field = 0; (word = strsep(&rest, " \n")); field++) {
            if (field == 2) device = word;
            if (field == 4) place = word;
            if (field > 5 && !strcmp(word, "-")) { type = strsep(&rest, " \n"); break; }
        }
        if (!device || !place || !type) continue;
        size_t put = 0;
        for (char *from = place; *from; put++) {
            if (from[0] == '\\' && from[1] && from[2] && from[3]) {
                place[put] = (char)((from[1] - '0') * 64 + (from[2] - '0') * 8 + (from[3] - '0'));
                from += 4;
            } else place[put] = *from++;
        }
        place[put] = 0;
        if (put == 1) put = 0;
        struct mount *more = realloc(mounts, (mounts_held + 1) * sizeof *more);
        if (!more) break;
        mounts = more;
        mounts[mounts_held] = (struct mount){kind_of_mount(type, device), put, strndup(place, put)};
        if (mounts[mounts_held].place) mounts_held++;
    }
    free(line);
    fclose(list);
}

// The kind, and into `to` the folder that the drive is mounted at. `told` gets how long that name is.
uint32_t sys_drive_of(const uint8_t *path, size_t length, uint8_t *to, size_t room, uint64_t *told, size_t counted) {
    if (!counted) return DRIVE_OTHER;
    told[0] = 0;
    char *here = NULL, *whole = NULL;
    size_t before = 0;
    if (!length || path[0] != '/') {
        here = getcwd(NULL, 0);
        if (!here) return DRIVE_OTHER;
        before = strlen(here) + 1;
    }
    whole = malloc(before + length + 1);
    if (!whole) {
        free(here);
        return DRIVE_OTHER;
    }
    if (here) {
        memcpy(whole, here, before - 1);
        whole[before - 1] = '/';
    }
    memcpy(whole + before, path, length);
    length += before;
    free(here);
    pthread_mutex_lock(&mounts_lock);
    read_mounts();
    const struct mount *own = NULL;
    // The last one mounted at a place hides those before it.
    for (size_t i = 0; i < mounts_held; i++) {
        const struct mount *one = &mounts[i];
        if (one->length > length || memcmp(one->place, whole, one->length) || (one->length < length && whole[one->length] != '/')) continue;
        if (!own || one->length >= own->length) own = one;
    }
    uint32_t kind = own ? own->kind : DRIVE_OTHER;
    if (own) {
        told[0] = own->length < room ? own->length : room;
        memcpy(to, own->place, told[0]);
    }
    pthread_mutex_unlock(&mounts_lock);
    free(whole);
    return kind;
}

// Whether a folder of the path, or its end, leads elsewhere. Asks only up to there.
uint32_t sys_drive_has_link(const uint8_t *path, size_t length) {
    char *text = text_of(path, length);
    if (!text) return 1;
    uint32_t leads = 0;
    for (size_t at = 1; at <= length && !leads; at++) {
        if (at < length && text[at] != '/') continue;
        char kept = text[at];
        struct stat about;
        text[at] = 0;
        int refused = lstat(text, &about);
        text[at] = kept;
        if (refused) break;
        leads = S_ISLNK(about.st_mode);
    }
    free(text);
    return leads;
}

// The drives that let somebody wait too long: how many calls still hang there, and whether one has answered since.
struct hanging { struct hanging *next; uint32_t calls; size_t length; uint8_t name[]; };
static pthread_mutex_t hanging_lock = PTHREAD_MUTEX_INITIALIZER;
static struct hanging *hanging_on;

static struct hanging **place_of_hanging(const uint8_t *name, size_t length) {
    struct hanging **place = &hanging_on;
    while (*place && ((*place)->length != length || memcmp((*place)->name, name, length))) place = &(*place)->next;
    return place;
}

// Twice the calls that hang there, and one more while nobody has had an answer in time since.
uint32_t sys_drive_hanging(const uint8_t *name, size_t length, int32_t change) {
    pthread_mutex_lock(&hanging_lock);
    struct hanging **place = place_of_hanging(name, length);
    if (!*place && change > 0) {
        *place = calloc(1, sizeof **place + length);
        if (*place) {
            (*place)->length = length;
            memcpy((*place)->name, name, length);
        }
    }
    uint32_t told = 0;
    if (*place) told = ((*place)->calls += (uint32_t)change) * 2 + 1;
    pthread_mutex_unlock(&hanging_lock);
    return told;
}

// It has answered: the next question may take its time again.
void sys_drive_answers(const uint8_t *name, size_t length) {
    pthread_mutex_lock(&hanging_lock);
    struct hanging **place = place_of_hanging(name, length), *own = *place;
    if (own && !own->calls) {
        *place = own->next;
        free(own);
    }
    pthread_mutex_unlock(&hanging_lock);
}

// Runs `work` on a thread that may wait as long as a drive likes. A thread that is done stays for ten seconds for the next one.
struct errand { struct errand *next; uint64_t (*work)(uint64_t); uint64_t given; };
static pthread_mutex_t errands_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t errands_came = PTHREAD_COND_INITIALIZER;
static struct errand *errands;
static uint32_t threads_free;

static void *run_errands(void *given) {
    struct errand *own = given;
    while (own) {
        own->work(own->given);
        free(own);
        struct timespec until;
        clock_gettime(CLOCK_REALTIME, &until);
        until.tv_sec += 10;
        pthread_mutex_lock(&errands_lock);
        threads_free++;
        while (!errands && pthread_cond_timedwait(&errands_came, &errands_lock, &until) != ETIMEDOUT) {}
        // Whoever left an errand has counted a thread off for it.
        own = errands;
        if (own) errands = own->next;
        else threads_free--;
        pthread_mutex_unlock(&errands_lock);
    }
    return NULL;
}

uint32_t sys_drive_send(uint64_t (*work)(uint64_t), uint64_t given) {
    struct errand *own = malloc(sizeof *own);
    if (!own) return 0;
    *own = (struct errand){NULL, work, given};
    pthread_mutex_lock(&errands_lock);
    int is_taken = threads_free > 0;
    if (is_taken) {
        threads_free--;
        own->next = errands;
        errands = own;
        pthread_cond_signal(&errands_came);
    }
    pthread_mutex_unlock(&errands_lock);
    if (is_taken) return 1;
    pthread_attr_t how;
    pthread_t thread;
    int refused = pthread_attr_init(&how);
    if (!refused) {
        refused = pthread_attr_setdetachstate(&how, PTHREAD_CREATE_DETACHED) || pthread_attr_setstacksize(&how, 1 << 20) || pthread_create(&thread, &how, run_errands, own);
        pthread_attr_destroy(&how);
    }
    if (refused) free(own);
    return !refused;
}
