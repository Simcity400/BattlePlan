#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct { uint8_t *to; uint64_t room, len; } names;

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
    WCHAR *base = malloc((size_t)wide * sizeof(WCHAR));
    if (!base) return 0;
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, base, wide);
    size_t len = (size_t)(wide - 1);
    int verbatim = len >= 4 && base[0] == L'\\' && base[1] == L'\\' && (base[2] == L'?' || base[2] == L'.') && base[3] == L'\\';
    if (!verbatim && len + 2 >= 248) {
        DWORD room = GetFullPathNameW(base, 0, NULL, NULL);
        while (room > 0) {
            WCHAR *whole = malloc(((size_t)room + 9) * sizeof(WCHAR));
            if (!whole) break;
            DWORD got = GetFullPathNameW(base, room, whole + 8, NULL);
            if (got == 0) { free(whole); break; }
            if (got >= room) { free(whole); room = got; continue; }
            free(base);
            int is_verbatim = got >= 4 && whole[8] == L'\\' && whole[9] == L'\\' && (whole[10] == L'?' || whole[10] == L'.') && whole[11] == L'\\';
            int is_share = !is_verbatim && got >= 2 && whole[8] == L'\\' && whole[9] == L'\\';
            const WCHAR *before = is_verbatim ? L"" : is_share ? L"\\\\?\\UNC\\" : L"\\\\?\\";
            size_t skipped = is_share ? 2u : 0u, put = wcslen(before), rest = (size_t)got - skipped;
            memmove(whole + put, whole + 8 + skipped, (rest + 1) * sizeof(WCHAR));
            if (put) memcpy(whole, before, put * sizeof(WCHAR));
            base = whole;
            len = put + rest;
            verbatim = 1;
            break;
        }
    }
    WCHAR *pattern = malloc((len + 3) * sizeof(WCHAR));
    if (!pattern) { free(base); return 0; }
    size_t out = 0;
    for (size_t k = 0; k < len; k++) {
        WCHAR c = base[k];
        if (verbatim && k >= 4 && c == L'/') c = L'\\';
        if (verbatim && k >= 4 && c == L'\\' && out > 0 && pattern[out - 1] == L'\\') continue;
        pattern[out++] = c;
    }
    free(base);
    while (out > (verbatim ? 4u : 0u) && (pattern[out - 1] == L'\\' || pattern[out - 1] == L'/')) out--;
    memcpy(pattern + out, L"\\*", 3 * sizeof(WCHAR));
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
