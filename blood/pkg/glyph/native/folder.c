// What a folder holds, in the order in which the system tells it. That order decides between fonts that suit equally well.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct { uint8_t *to; uint64_t room, len; } names;

// `f` a file, `d` a folder, `l` a link, then the name in UTF-8 and a 0. Counts on when the room is used up.
static void add(names *n, char kind, const char *name) {
    uint64_t len = strlen(name) + 2;
    if (n->len + len <= n->room) {
        n->to[n->len] = (uint8_t)kind;
        memcpy(n->to + n->len + 1, name, len - 1);
    }
    n->len += len;
}

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

static int list(const char *path, names *n) {
    int wide = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, NULL, 0);
    if (wide <= 0) return 0;
    WCHAR *pattern = malloc(((size_t)wide + 2) * sizeof(WCHAR));
    if (!pattern) return 0;
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, pattern, wide);
    memcpy(pattern + wide - 1, L"\\*", 3 * sizeof(WCHAR));
    WIN32_FIND_DATAW found;
    HANDLE search = FindFirstFileExW(pattern, FindExInfoBasic, &found, FindExSearchNameMatch, NULL, 0);
    free(pattern);
    if (search == INVALID_HANDLE_VALUE) return 0;
    do {
        char name[MAX_PATH * 3 + 1];
        if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, found.cFileName, -1, name, sizeof name, NULL, NULL)) continue;
        if (!strcmp(name, ".") || !strcmp(name, "..")) continue;
        int link = (found.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) && IsReparseTagNameSurrogate(found.dwReserved0);
        add(n, link ? 'l' : found.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY ? 'd' : 'f', name);
    } while (FindNextFileW(search, &found));
    FindClose(search);
    return 1;
}
#else
#include <dirent.h>
#include <fcntl.h>
#include <sys/stat.h>

static int list(const char *path, names *n) {
    DIR *folder = opendir(path);
    if (!folder) return 0;
    for (struct dirent *entry; (entry = readdir(folder));) {
        if (!strcmp(entry->d_name, ".") || !strcmp(entry->d_name, "..")) continue;
        char kind = entry->d_type == DT_REG ? 'f' : entry->d_type == DT_DIR ? 'd' : entry->d_type == DT_LNK ? 'l' : 0;
        struct stat about;
        if (entry->d_type == DT_UNKNOWN && !fstatat(dirfd(folder), entry->d_name, &about, AT_SYMLINK_NOFOLLOW))
            kind = S_ISREG(about.st_mode) ? 'f' : S_ISDIR(about.st_mode) ? 'd' : S_ISLNK(about.st_mode) ? 'l' : 0;
        if (kind) add(n, kind, entry->d_name);
    }
    closedir(folder);
    return 1;
}
#endif

// Returns how many bytes the names take, which may be more than `room`, or -1 for a folder that can't be read.
int64_t glyph_folder_names(const uint8_t *path, uint64_t len, uint8_t *to, uint64_t room) {
    if (memchr(path, 0, len)) return -1;
    char *text = malloc(len + 1);
    if (!text) return -1;
    memcpy(text, path, len);
    text[len] = 0;
    names n = {to, room, 0};
    int there = list(text, &n);
    free(text);
    return there ? (int64_t)n.len : -1;
}
