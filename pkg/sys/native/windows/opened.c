#include <stdint.h>
#include <windows.h>

static HANDLE held(uint64_t file) { return (HANDLE)(uintptr_t)file; }

uint32_t sys_opened_busy(uint64_t file, uint32_t writing) {
    DWORD access = GENERIC_READ | (writing ? GENERIC_WRITE : 0);
    HANDLE alone = ReOpenFile(held(file), access, FILE_SHARE_READ | FILE_SHARE_DELETE, 0);
    if (alone == INVALID_HANDLE_VALUE || !alone) return GetLastError() == ERROR_SHARING_VIOLATION;
    CloseHandle(alone);
    return 0;
}

uint32_t sys_opened_claim(uint64_t file) {
    OVERLAPPED place = {0};
    place.Offset = 0xffff0000u;
    place.OffsetHigh = 0x7fffffffu;
    return LockFileEx(held(file), LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &place) != 0;
}

uint64_t sys_opened_path(uint64_t file, uint8_t *to, size_t room) {
    HANDLE heap = GetProcessHeap();
    const DWORD most = 32768;
    wchar_t *path = HeapAlloc(heap, 0, most * sizeof *path);
    if (!path) return 0;
    DWORD length = GetFinalPathNameByHandleW(held(file), path, most, 0);
    int bytes = length && length < most && room <= INT_MAX ? WideCharToMultiByte(CP_UTF8, 0, path, (int)length, (char *)to, (int)room, NULL, NULL) : 0;
    HeapFree(heap, 0, path);
    return (uint64_t)bytes;
}
