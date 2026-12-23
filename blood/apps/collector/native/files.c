/* The files the recorder of today reads: `status.json`, `not-continued.json`, `progress`, the failure witness and its
 * detail. Their names, their bytes and the way they are replaced are those of the Rust collector (status_file.rs,
 * progress.rs, terminal.rs and worker_panic.rs). All of it works after a trap and without a byte of memory. */
#include "core.h"
#include <stdio.h>
#include <winioctl.h>

/* `units` includes the zero at the end. The folder is <session>, without a backslash behind it. */
static wchar_t *paths[2], *nexts[2];
static u64 session, process_start;
u32 core_session_at(const wchar_t *folder, u64 units, u64 id, u64 start) {
    static const wchar_t *const names[] = {L"\\status.json", L"\\not-continued.json"};
    for (u32 i = 0; i < 2; i++) {
        size_t room = (units + 32) * sizeof *folder;
        paths[i] = core_zeroed(room);
        nexts[i] = core_zeroed(room);
        if (!paths[i] || !nexts[i]) return 0;
        wcscat(wcscpy(paths[i], folder), names[i]);
        wcscat(wcscpy(nexts[i], paths[i]), L".tmp");
    }
    session = id;
    process_start = start;
    return 1;
}
u32 core_has_session(void) { return paths[1] != NULL; }

/* A file that somebody looks at just now can be busy for a moment. */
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
/* Puts `next` in the place of `path` at once, also while somebody reads the old one. A drive that can't do it the new way
 * gets the old one. */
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

/* ---- progress ---- */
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
/* One write, so lines of two threads don't mix. What doesn't fit is cut off, and the line still ends. */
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

/* The same for words of Blood. A sign that would end the line early becomes a space. */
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
/* The words of the first trap, or an empty text. */
const char *core_first_panic(void) { return atomic_load(&has_panicked) ? panicked : ""; }

/* ---- the failure witness ---- */
/* Blood keeps the record ready, as everything stands after each hour: who we are, the campaign, the hour, and how far the
 * recording is written. Only the phase, the code and the checksum are added here. */
__declspec(thread) u32 core_phase;
enum { WITNESS_BYTES = 256, PHASE = 11, CODE = 12, CHECKSUM = 252, RESERVE = 1 };
static uint8_t prepared[WITNESS_BYTES];
static SRWLOCK witness_lock = SRWLOCK_INIT;
static _Atomic(u32) witnessed;
void core_witness_keep(const uint8_t *record, size_t length) {
    if (length != WITNESS_BYTES) return;
    AcquireSRWLockExclusive(&witness_lock);
    memcpy(prepared, record, length);
    ReleaseSRWLockExclusive(&witness_lock);
}
static u32 crc32(const uint8_t *bytes, size_t length) {
    u32 crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
/* No memory was left, so hours are missing that nobody may count on. The recorder sees this file at once, calls us off and
 * keeps what was written. Only the first failure is told. */
void core_witness_failure(const char *what) {
    HANDLE file = (HANDLE)core_held(WITNESS), detail = (HANDLE)core_held(DETAIL);
    uint8_t record[WITNESS_BYTES];
    OVERLAPPED start = {0};
    DWORD written = 0;
    if (!file || atomic_exchange(&witnessed, 1)) return;
    AcquireSRWLockExclusive(&witness_lock);
    memcpy(record, prepared, sizeof record);
    ReleaseSRWLockExclusive(&witness_lock);
    if (detail) {
        char text[256];
        int n = snprintf(text, sizeof text, "{\"session\":%llu,\"process_start_time\":%llu,\"family\":\"%s\",\"requested_bytes\":%llu}\n", session, process_start, what, core_refused_bytes);
        if (n > 0 && n < (int)sizeof text) { WriteFile(detail, text, (DWORD)n, &written, NULL); FlushFileBuffers(detail); }
    }
    record[PHASE] = (uint8_t)(core_phase ? core_phase : P_CALLBACK);
    record[CODE] = RESERVE;
    u32 sum = crc32(record, CHECKSUM);
    memcpy(record + CHECKSUM, &sum, sizeof sum);
    WriteFile(file, record, sizeof record, &written, &start);
    FlushFileBuffers(file);
}
u32 core_has_witnessed(void) { return atomic_load(&witnessed); }
