#include "core.h"
#include <winioctl.h>

static wchar_t *long_folder(const wchar_t *folder, size_t *out_len) {
    size_t len = wcslen(folder);
    int verbatim = len >= 4 && folder[0] == L'\\' && folder[1] == L'\\' && (folder[2] == L'?' || folder[2] == L'.') && folder[3] == L'\\';
    if (verbatim) {
        wchar_t *copy = core_zeroed((len + 1) * sizeof *copy);
        if (!copy) return NULL;
        memcpy(copy, folder, len * sizeof *copy);
        *out_len = len;
        return copy;
    }
    DWORD room = GetFullPathNameW(folder, 0, NULL, NULL);
    while (room > 0) {
        wchar_t *buf = core_zeroed(((size_t)room + 9) * sizeof *buf);
        if (!buf) return NULL;
        DWORD got = GetFullPathNameW(folder, room, buf + 8, NULL);
        if (got == 0) { core_free(buf); break; }
        if (got >= room) { core_free(buf); room = got; continue; }
        int is_verbatim = got >= 4 && buf[8] == L'\\' && buf[9] == L'\\' && (buf[10] == L'?' || buf[10] == L'.') && buf[11] == L'\\';
        int is_share = !is_verbatim && got >= 2 && buf[8] == L'\\' && buf[9] == L'\\';
        const wchar_t *prefix = is_verbatim ? L"" : is_share ? L"\\\\?\\UNC\\" : L"\\\\?\\";
        size_t skip = is_share ? 2u : 0u, pre = wcslen(prefix), rest = (size_t)got - skip;
        memmove(buf + pre, buf + 8 + skip, (rest + 1) * sizeof *buf);
        if (pre) memcpy(buf, prefix, pre * sizeof *buf);
        *out_len = pre + rest;
        return buf;
    }
    wchar_t *copy = core_zeroed((len + 1) * sizeof *copy);
    if (!copy) return NULL;
    memcpy(copy, folder, len * sizeof *copy);
    *out_len = len;
    return copy;
}

enum { FILES = 4 };
static wchar_t *paths[FILES], *nexts[FILES];
void core_progress_of(u64 session, u64 process_start);
u32 core_session_at(const wchar_t *folder, u64 units, u64 id, u64 start) {
    static const wchar_t *const names[FILES] = {L"\\status.json", L"\\not-continued.json", L"\\content.json", L"\\history-requests\\detached"};
    (void)units;
    size_t len = 0;
    wchar_t *base = long_folder(folder, &len);
    if (!base) return 0;
    int verbatim = len >= 4 && base[0] == L'\\' && base[1] == L'\\' && (base[2] == L'?' || base[2] == L'.') && base[3] == L'\\';
    for (u32 i = 0; i < FILES; i++) {
        size_t room = (len + 32) * sizeof *base;
        paths[i] = core_zeroed(room);
        nexts[i] = core_zeroed(room);
        if (!paths[i] || !nexts[i]) { core_free(base); return 0; }
        size_t out = 0;
        for (size_t k = 0; k < len; k++) {
            wchar_t c = base[k];
            if (verbatim && k >= 4 && c == L'/') c = L'\\';
            if (verbatim && k >= 4 && c == L'\\' && out > 0 && paths[i][out - 1] == L'\\') continue;
            paths[i][out++] = c;
        }
        while (out > (verbatim ? 4u : 0u) && (paths[i][out - 1] == L'\\' || paths[i][out - 1] == L'/')) out--;
        paths[i][out] = 0;
        wcscat(paths[i], names[i]);
        wcscat(wcscpy(nexts[i], paths[i]), L".tmp");
    }
    core_free(base);
    core_progress_of(id, start);
    return 1;
}
u32 core_has_session(void) { return paths[FILES - 1] != NULL; }

enum { RETRY_MS = 250 };
static int is_busy(DWORD why) { return why == ERROR_ACCESS_DENIED || why == ERROR_SHARING_VIOLATION; }
static u32 write_once(const wchar_t *path, const void *bytes, size_t length) {
    DWORD written = 0;
    HANDLE file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return 0;
    int whole = WriteFile(file, bytes, (DWORD)length, &written, NULL) && written == length;
    DWORD why = GetLastError();
    CloseHandle(file);
    if (!whole) SetLastError(why);
    return whole;
}
static u32 replace_once(const wchar_t *next, const wchar_t *path) {
    static _Atomic(u32) unsupported;
    static __declspec(align(8)) uint8_t room[70000];
    static SRWLOCK one = SRWLOCK_INIT;
    size_t bytes = wcslen(path) * sizeof *path;
    if (!atomic_load(&unsupported) && offsetof(FILE_RENAME_INFO, FileName) + bytes + 2 <= sizeof room) {
        HANDLE file = CreateFileW(next, DELETE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
        if (file == INVALID_HANDLE_VALUE) return 0;
        AcquireSRWLockExclusive(&one);
        FILE_RENAME_INFO *info = (FILE_RENAME_INFO *)room;
        info->Flags = FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS;
        info->RootDirectory = NULL;
        info->FileNameLength = (DWORD)bytes;
        memcpy(info->FileName, path, bytes + 2);
        u32 done = SetFileInformationByHandle(file, FileRenameInfoEx, info, (DWORD)(offsetof(FILE_RENAME_INFO, FileName) + bytes + 2));
        DWORD why = GetLastError();
        ReleaseSRWLockExclusive(&one);
        CloseHandle(file);
        if (done) return 1;
        SetLastError(why);
        if (why != ERROR_INVALID_FUNCTION && why != ERROR_NOT_SUPPORTED && why != ERROR_INVALID_PARAMETER) return 0;
        atomic_store(&unsupported, 1);
    }
    return MoveFileExW(next, path, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) != 0;
}
u32 core_file_write(u32 file, const uint8_t *text, size_t length) {
    u64 since = GetTickCount64();
    while (!write_once(nexts[file], text, length)) {
        if (!is_busy(GetLastError()) || GetTickCount64() - since >= RETRY_MS) return 0;
        Sleep(1);
    }
    since = GetTickCount64();
    while (!replace_once(nexts[file], paths[file])) {
        if (!is_busy(GetLastError()) || GetTickCount64() - since >= RETRY_MS) return 0;
        Sleep(1);
    }
    return 1;
}

void core_tell_detached(void) {
    static const char text[] = "history leases released";
    static wchar_t folder[32768];
    const wchar_t *path = paths[DETACHED_FILE];
    if (!core_has_session()) return;
    size_t length = wcslen(path);
    while (path[--length] != L'\\') {}
    if (length < ARRAYSIZE(folder)) { memcpy(folder, path, length * sizeof *path); CreateDirectoryW(folder, NULL); }
    if (!core_file_write(DETACHED_FILE, (const uint8_t *)text, sizeof text - 1)) core_step("history_release_acknowledgement_failed", NULL, (i64)GetLastError());
}
