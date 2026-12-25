#include <stdint.h>
#include <stdio.h>
#include <windows.h>

static wchar_t *path_for_windows(const uint8_t *path, size_t length) {
    static const wchar_t plain[] = L"\\\\?\\", share[] = L"\\\\?\\UNC\\";
    HANDLE heap = GetProcessHeap();
    int count = length && length < INT_MAX ? MultiByteToWideChar(CP_UTF8, 0, (const char *)path, (int)length, NULL, 0) : 0;
    wchar_t *text = HeapAlloc(heap, HEAP_ZERO_MEMORY, ((size_t)count + 1) * sizeof *text);
    if (!text || !count) return text;
    MultiByteToWideChar(CP_UTF8, 0, (const char *)path, (int)length, text, count);
    if (count + 1 < 248 || !wcsncmp(text, plain, 4)) return text;
    DWORD room = GetFullPathNameW(text, 0, NULL, NULL);
    wchar_t *whole = HeapAlloc(heap, HEAP_ZERO_MEMORY, ((size_t)room + 8) * sizeof *whole);
    if (!whole || !GetFullPathNameW(text, room, whole + 8, NULL)) {
        if (whole) HeapFree(heap, 0, whole);
        return text;
    }
    HeapFree(heap, 0, text);
    int is_share = whole[8] == L'\\' && whole[9] == L'\\';
    const wchar_t *before = is_share ? share : plain;
    size_t skipped = is_share ? 2 : 0, put = wcslen(before);
    size_t rest = wcslen(whole + 8 + skipped);
    memmove(whole + put, whole + 8 + skipped, (rest + 1) * sizeof *whole);
    memcpy(whole, before, put * sizeof *whole);
    return whole;
}

uint32_t sys_file_refusal(const uint8_t *path, size_t length) {
    wchar_t *text = path_for_windows(path, length);
    if (!text) return ERROR_NOT_ENOUGH_MEMORY;
    HANDLE file = CreateFileW(text, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    DWORD refusal = file == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    HeapFree(GetProcessHeap(), 0, text);
    if (file == INVALID_HANDLE_VALUE) return refusal;
    uint8_t bytes[4096];
    DWORD count = 1;
    while (count && !refusal)
        if (!ReadFile(file, bytes, sizeof bytes, &count, NULL)) refusal = GetLastError();
    CloseHandle(file);
    return refusal;
}

uint64_t sys_error_words(uint32_t code, uint8_t *to, size_t room) {
    wchar_t text[2048];
    DWORD count = FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, code, 0, text, 2048, NULL);
    if (!count) {
        int written = snprintf((char *)to, room, "OS Error %d (FormatMessageW() returned error %d)", (int)code, (int)GetLastError());
        return written < 0 ? 0 : (uint64_t)written;
    }
    while (count && text[count - 1] && wcschr(L" \t\n\f\r", text[count - 1])) count--;
    return (uint64_t)WideCharToMultiByte(CP_UTF8, 0, text, (int)count, (char *)to, (int)room, NULL, NULL);
}

struct sys_listed { uint32_t kind, name; uint64_t length, volume, identity, modified, changed; };
enum { LISTED_FILE, LISTED_FOLDER, LISTED_LINK, LISTED_OTHER, LISTED_NO_TEXT, LISTED_DATED = 256 };

uint64_t sys_open_folder(const uint8_t *path, size_t length, uint64_t *told, size_t counted) {
    if (counted < 4) return 0;
    wchar_t *text = path_for_windows(path, length);
    if (!text) {
        told[0] = ERROR_NOT_ENOUGH_MEMORY;
        return 0;
    }
    HANDLE folder = CreateFileW(text, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    DWORD refusal = folder == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    HeapFree(GetProcessHeap(), 0, text);
    if (folder == INVALID_HANDLE_VALUE) {
        told[0] = refusal ? refusal : ERROR_INVALID_FUNCTION;
        return 0;
    }
    BY_HANDLE_FILE_INFORMATION about = {.dwVolumeSerialNumber = (DWORD)told[1]};
    if (!told[1]) {
        if (!GetFileInformationByHandle(folder, &about)) refusal = GetLastError();
        else if (!(about.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) refusal = ERROR_DIRECTORY;
    }
    told[0] = refusal ? refusal : about.dwVolumeSerialNumber;
    if (!refusal) return (uint64_t)(uintptr_t)folder;
    CloseHandle(folder);
    return 0;
}

static uint32_t narrowed(const wchar_t *name, int units, uint8_t *to) {
    int at = 0;
    for (; at < units && name[at] < 128; at++) to[at] = (uint8_t)name[at];
    if (at == units) return (uint32_t)units;
    return (uint32_t)WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, name, units, (char *)to, units * 3, NULL, NULL);
}

struct told_entry { uint32_t next, attributes, tag; int units; const wchar_t *name; uint64_t length, identity, modified, changed; };

static struct told_entry entry_at(const uint8_t *batch, int extended) {
    if (extended) {
        const FILE_ID_EXTD_DIR_INFO *info = (const FILE_ID_EXTD_DIR_INFO *)batch;
        uint64_t identity[2];
        memcpy(identity, &info->FileId, sizeof identity);
        return (struct told_entry){info->NextEntryOffset, info->FileAttributes, info->ReparsePointTag, (int)(info->FileNameLength / sizeof(wchar_t)), info->FileName, (uint64_t)info->EndOfFile.QuadPart, identity[1] ? 0 : identity[0], (uint64_t)info->LastWriteTime.QuadPart, (uint64_t)info->ChangeTime.QuadPart};
    }
    const FILE_ID_BOTH_DIR_INFO *info = (const FILE_ID_BOTH_DIR_INFO *)batch;
    return (struct told_entry){info->NextEntryOffset, info->FileAttributes, info->EaSize, (int)(info->FileNameLength / sizeof(wchar_t)), info->FileName, (uint64_t)info->EndOfFile.QuadPart, (uint64_t)info->FileId.QuadPart, (uint64_t)info->LastWriteTime.QuadPart, (uint64_t)info->ChangeTime.QuadPart};
}

uint32_t sys_list_on(uint64_t folder, uint64_t volume, uint8_t *to, size_t room, uint64_t *told, size_t counted) {
    enum { FIRST, ENDED, EXTENDED, OLDER };
    _Alignas(8) uint8_t batch[1 << 15];
    if (counted < 4 || room < sizeof batch + sizeof batch / 2) return ERROR_INVALID_PARAMETER;
    uint64_t way = told[3];
    told[0] = told[1] = told[2] = 0;
    HANDLE of = (HANDLE)(uintptr_t)folder;
    BOOL got = way != OLDER && GetFileInformationByHandleEx(of, FileIdExtdDirectoryInfo, batch, sizeof batch);
    if (got) told[3] = EXTENDED;
    else if (way == OLDER || (way == FIRST && GetLastError() != ERROR_NO_MORE_FILES)) {
        got = GetFileInformationByHandleEx(of, FileIdBothDirectoryInfo, batch, sizeof batch);
        told[3] = OLDER;
    }
    if (!got) {
        DWORD refusal = GetLastError();
        if (refusal != ERROR_NO_MORE_FILES) return refusal ? refusal : ERROR_INVALID_FUNCTION;
        told[3] = ENDED;
        return 0;
    }
    uint64_t used = 0;
    for (size_t at = 0;;) {
        const struct told_entry one = entry_at(batch + at, told[3] == EXTENDED);
        if (!(one.units == 1 && one.name[0] == L'.') && !(one.units == 2 && one.name[0] == L'.' && one.name[1] == L'.')) {
            struct sys_listed row = {LISTED_FILE, 0, 0, 0, 0, 0, 0};
            uint8_t *text = to + used + sizeof row;
            row.name = narrowed(one.name, one.units, text);
            if (!row.name) {
                row.kind = LISTED_NO_TEXT;
                row.name = (uint32_t)one.units * 2;
                memcpy(text, one.name, row.name);
            } else if (one.attributes & FILE_ATTRIBUTE_REPARSE_POINT && one.tag & 0x20000000) row.kind = LISTED_LINK;
            else if (one.attributes & FILE_ATTRIBUTE_DIRECTORY) row.kind = LISTED_FOLDER;
            else if (one.identity && one.identity != UINT64_MAX && (int64_t)one.modified > 0 && (int64_t)one.changed > 0) row = (struct sys_listed){LISTED_FILE | LISTED_DATED, row.name, one.length, volume, one.identity, one.modified, one.changed};
            else told[2]++;
            memcpy(to + used, &row, sizeof row);
            uint64_t end = used + sizeof row + row.name;
            used = (end + 7) & ~(uint64_t)7;
            memset(to + end, 0, used - end);
            told[1]++;
        }
        if (!one.next || one.next > sizeof batch - sizeof(FILE_ID_EXTD_DIR_INFO) - at) break;
        at += one.next;
    }
    told[0] = used;
    return 0;
}

void sys_shut_folder(uint64_t folder) { CloseHandle((HANDLE)(uintptr_t)folder); }

static uint32_t state_of(HANDLE file, uint64_t *told) {
    BY_HANDLE_FILE_INFORMATION about;
    FILE_BASIC_INFO dates;
    if (!GetFileInformationByHandle(file, &about) || !GetFileInformationByHandleEx(file, FileBasicInfo, &dates, sizeof dates)) return GetLastError();
    told[1] = (uint64_t)about.nFileSizeHigh << 32 | about.nFileSizeLow;
    told[2] = about.dwVolumeSerialNumber;
    told[3] = (uint64_t)about.nFileIndexHigh << 32 | about.nFileIndexLow;
    told[4] = (uint64_t)dates.LastWriteTime.QuadPart;
    told[5] = (uint64_t)dates.ChangeTime.QuadPart;
    told[6] = about.nNumberOfLinks;
    return 0;
}

uint32_t sys_file_state(uint64_t file, uint64_t *told, size_t counted) {
    FILE_STANDARD_INFO about;
    FILE_BASIC_INFO dates;
    HANDLE of = (HANDLE)(uintptr_t)file;
    if (counted < 7) return ERROR_INVALID_PARAMETER;
    if (!GetFileInformationByHandleEx(of, FileStandardInfo, &about, sizeof about) || !GetFileInformationByHandleEx(of, FileBasicInfo, &dates, sizeof dates)) return GetLastError();
    told[1] = (uint64_t)about.EndOfFile.QuadPart;
    told[4] = (uint64_t)dates.LastWriteTime.QuadPart;
    told[5] = (uint64_t)dates.ChangeTime.QuadPart;
    return 0;
}

uint64_t sys_open_file(const uint8_t *path, size_t length, uint64_t *told, size_t counted) {
    if (counted < 7) return 0;
    wchar_t *text = path_for_windows(path, length);
    if (!text) {
        told[0] = ERROR_NOT_ENOUGH_MEMORY;
        return 0;
    }
    HANDLE file = CreateFileW(text, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_SEQUENTIAL_SCAN, NULL);
    told[0] = file == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    HeapFree(GetProcessHeap(), 0, text);
    if (file == INVALID_HANDLE_VALUE) return 0;
    told[0] = state_of(file, told);
    if (told[0]) {
        CloseHandle(file);
        return 0;
    }
    return (uint64_t)(uintptr_t)file;
}

uint64_t sys_read_on(uint64_t file, uint8_t *to, size_t room) {
    size_t got = 0;
    while (got < room) {
        DWORD count = 0, want = room - got > 1u << 30 ? 1u << 30 : (DWORD)(room - got);
        if (!ReadFile((HANDLE)(uintptr_t)file, to + got, want, &count, NULL)) return UINT64_MAX;
        if (!count) break;
        got += count;
    }
    return got;
}

void sys_shut_file(uint64_t file) { CloseHandle((HANDLE)(uintptr_t)file); }
