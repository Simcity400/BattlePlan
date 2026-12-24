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

uint32_t sys_list_folder(const uint8_t *path, size_t length, uint8_t *to, size_t room, uint64_t *told, size_t counted) {
    enum { BATCH = 1 << 16 };
    if (counted < 2) return ERROR_INVALID_PARAMETER;
    told[0] = told[1] = 0;
    HANDLE heap = GetProcessHeap();
    wchar_t *text = path_for_windows(path, length);
    if (!text) return ERROR_NOT_ENOUGH_MEMORY;
    HANDLE folder = CreateFileW(text, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    DWORD refusal = folder == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    HeapFree(heap, 0, text);
    if (folder == INVALID_HANDLE_VALUE) return refusal ? refusal : ERROR_INVALID_FUNCTION;
    BY_HANDLE_FILE_INFORMATION about;
    uint8_t *batch = HeapAlloc(heap, 0, BATCH);
    if (!batch) refusal = ERROR_NOT_ENOUGH_MEMORY;
    else if (!GetFileInformationByHandle(folder, &about)) refusal = GetLastError();
    else if (!(about.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) refusal = ERROR_DIRECTORY;
    uint64_t used = 0;
    while (!refusal) {
        if (!GetFileInformationByHandleEx(folder, FileIdBothDirectoryInfo, batch, BATCH)) {
            refusal = GetLastError();
            if (refusal == ERROR_NO_MORE_FILES) refusal = 0;
            break;
        }
        for (size_t at = 0;;) {
            const FILE_ID_BOTH_DIR_INFO *info = (const FILE_ID_BOTH_DIR_INFO *)(batch + at);
            int units = (int)(info->FileNameLength / sizeof(wchar_t));
            const wchar_t *name = info->FileName;
            if (!(units == 1 && name[0] == L'.') && !(units == 2 && name[0] == L'.' && name[1] == L'.')) {
                struct sys_listed row = {LISTED_FILE, 0, (uint64_t)info->EndOfFile.QuadPart, about.dwVolumeSerialNumber, (uint64_t)info->FileId.QuadPart, (uint64_t)info->LastWriteTime.QuadPart, (uint64_t)info->ChangeTime.QuadPart};
                int leads_on = info->FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT && info->EaSize & 0x20000000;
                if (leads_on) row.kind = LISTED_LINK;
                else if (info->FileAttributes & FILE_ATTRIBUTE_DIRECTORY) row.kind = LISTED_FOLDER;
                else if (row.identity && row.identity != UINT64_MAX && info->LastWriteTime.QuadPart > 0 && info->ChangeTime.QuadPart > 0) row.kind |= LISTED_DATED;
                int bytes = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, name, units, NULL, 0, NULL, NULL);
                int is_text = bytes > 0;
                if (!is_text) {
                    row.kind = LISTED_NO_TEXT;
                    bytes = units * 2;
                }
                row.name = (uint32_t)bytes;
                uint64_t whole = (sizeof row + (uint64_t)bytes + 7) & ~(uint64_t)7;
                if (used + whole <= room) {
                    memset(to + used + whole - 8, 0, 8);
                    memcpy(to + used, &row, sizeof row);
                    if (is_text) WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, name, units, (char *)(to + used + sizeof row), bytes, NULL, NULL);
                    else memcpy(to + used + sizeof row, name, (size_t)bytes);
                }
                used += whole;
                told[1]++;
            }
            if (!info->NextEntryOffset || info->NextEntryOffset > BATCH - sizeof *info - at) break;
            at += info->NextEntryOffset;
        }
    }
    told[0] = used;
    if (batch) HeapFree(heap, 0, batch);
    CloseHandle(folder);
    return refusal;
}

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
    return counted < 7 ? ERROR_INVALID_PARAMETER : state_of((HANDLE)(uintptr_t)file, told);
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
