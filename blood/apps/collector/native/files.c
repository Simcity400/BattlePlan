#include "core.h"
#include <stdio.h>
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

static wchar_t *paths[2], *nexts[2];
static u64 session, process_start;
u32 core_session_at(const wchar_t *folder, u64 units, u64 id, u64 start) {
    static const wchar_t *const names[] = {L"\\status.json", L"\\not-continued.json"};
    (void)units;
    size_t len = 0;
    wchar_t *base = long_folder(folder, &len);
    if (!base) return 0;
    int verbatim = len >= 4 && base[0] == L'\\' && base[1] == L'\\' && (base[2] == L'?' || base[2] == L'.') && base[3] == L'\\';
    for (u32 i = 0; i < 2; i++) {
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
    session = id;
    process_start = start;
    return 1;
}
u32 core_has_session(void) { return paths[1] != NULL; }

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

static LARGE_INTEGER opened;
void core_progress_opened(void) { QueryPerformanceCounter(&opened); }
static u64 milliseconds(void) {
    LARGE_INTEGER now, second;
    QueryPerformanceCounter(&now);
    QueryPerformanceFrequency(&second);
    return (u64)(now.QuadPart - opened.QuadPart) * 1000 / (u64)second.QuadPart;
}
static size_t digits(char *out, u64 value) {
    char back[20];
    size_t n = 0;
    do back[n++] = (char)('0' + value % 10); while (value /= 10);
    for (size_t i = 0; i < n; i++) out[i] = back[n - 1 - i];
    return n;
}
static void line(char *text, size_t room, const char *a, const char *b, const char *c, i64 count) {
    HANDLE file = (HANDLE)core_held(PROGRESS);
    DWORD written;
    if (!file) return;
    size_t n = digits(text, milliseconds());
    text[n++] = ' ';
    const char *parts[] = {a, b, c};
    for (u32 i = 0; i < 3; i++) for (const char *p = parts[i]; p && *p && n < room - 1;) text[n++] = *p++;
    if (count >= 0 && n + 21 < room) {
        text[n++] = ' ';
        n += digits(text + n, (u64)count);
    }
    text[n++] = '\n';
    WriteFile(file, text, (DWORD)n, &written, NULL);
}
void core_step(const char *step, const char *more, i64 count) {
    char text[160];
    line(text, sizeof text, step, more, NULL, count);
}

void core_say(const uint8_t *text, size_t length, i64 count) {
    char words[160];
    size_t n = length < sizeof words ? length : sizeof words - 1;
    for (size_t i = 0; i < n; i++) words[i] = text[i] < ' ' ? ' ' : (char)text[i];
    words[n] = 0;
    core_step(words, NULL, count);
}

static char panicked[512];
static _Atomic(u32) has_panicked;
void core_panicked(const char *what, const char *text) {
    char message[512], whole[600];
    core_join(message, sizeof message, what, " panicked: ", text);
    if (!atomic_exchange(&has_panicked, 1)) core_join(panicked, sizeof panicked, message, NULL, NULL);
    line(whole, sizeof whole, "worker_panic ", message, NULL, -1);
}
const char *core_first_panic(void) { return atomic_load(&has_panicked) ? panicked : ""; }

__declspec(thread) u32 core_phase;
__declspec(thread) i64 core_attempted_hour = NO_HOUR;
enum { WITNESS_BYTES = 256, FLAGS = 10, HAS_HOUR = 8, PHASE = 11, CODE = 12, HOUR_AT = 84, CHECKSUM = 252, RESERVE = 1 };
static uint8_t *prepared;
static size_t prepared_bytes, prepared_room;
static SRWLOCK witness_lock = SRWLOCK_INIT;
static _Atomic(u32) witnessed;
u32 core_witness_keep(const uint8_t *records, size_t length) {
    uint8_t *old = NULL, *larger = length > prepared_room ? core_zeroed(length) : NULL;
    if (length > prepared_room && !larger) return 0;
    AcquireSRWLockExclusive(&witness_lock);
    if (larger) { old = prepared; prepared = larger; prepared_room = length; }
    memcpy(prepared, records, length);
    prepared_bytes = length;
    ReleaseSRWLockExclusive(&witness_lock);
    core_free(old);
    return 1;
}
static u32 crc32(const uint8_t *bytes, size_t length) {
    u32 crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
void core_witness_failure(const char *what) {
    HANDLE file = (HANDLE)core_held(WITNESS), detail = (HANDLE)core_held(DETAIL);
    DWORD written = 0;
    if (!file || atomic_exchange(&witnessed, 1)) return;
    if (detail) {
        char text[256];
        int n = snprintf(text, sizeof text, "{\"session\":%llu,\"process_start_time\":%llu,\"family\":\"%s\",\"requested_bytes\":%llu}\n", session, process_start, what, core_refused_bytes);
        if (n > 0 && n < (int)sizeof text) { WriteFile(detail, text, (DWORD)n, &written, NULL); FlushFileBuffers(detail); }
    }
    AcquireSRWLockExclusive(&witness_lock);
    for (size_t at = 0; at + WITNESS_BYTES <= prepared_bytes; at += WITNESS_BYTES) {
        OVERLAPPED place = {.Offset = (DWORD)at};
        uint8_t record[WITNESS_BYTES];
        memcpy(record, prepared + at, sizeof record);
        record[PHASE] = (uint8_t)(core_phase ? core_phase : P_CALLBACK);
        record[CODE] = RESERVE;
        if (!at && core_attempted_hour != NO_HOUR) {
            i32 hour = (i32)core_attempted_hour;
            record[FLAGS] |= HAS_HOUR;
            memcpy(record + HOUR_AT, &hour, sizeof hour);
        }
        u32 sum = crc32(record, CHECKSUM);
        memcpy(record + CHECKSUM, &sum, sizeof sum);
        if (!WriteFile(file, record, sizeof record, &written, &place)) break;
    }
    ReleaseSRWLockExclusive(&witness_lock);
    FlushFileBuffers(file);
}
u32 core_has_witnessed(void) { return atomic_load(&witnessed); }
