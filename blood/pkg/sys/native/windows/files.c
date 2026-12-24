#include <stdint.h>
#include <stdio.h>
#include <windows.h>

/* The path as Rust's standard library hands it to Windows: a long one whole and behind \\?\. */
static wchar_t *wide(const uint8_t *path, size_t length) {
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
    wchar_t *text = wide(path, length);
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
