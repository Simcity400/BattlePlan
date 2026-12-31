#include <stdint.h>
#include <windows.h>

#define NOT_CONFIRMED (1ull << 32)

struct unbounded_rename { DWORD flags; HANDLE root; DWORD length; WCHAR name[1]; };

static void drop(void *memory) { if (memory) HeapFree(GetProcessHeap(), 0, memory); }

static wchar_t *whole_path(const uint8_t *path, size_t length, uint32_t *refusal) {
    HANDLE heap = GetProcessHeap();
    *refusal = ERROR_INVALID_PARAMETER;
    if (!length || length >= INT_MAX / 2 || memchr(path, 0, length)) return NULL;
    int count = MultiByteToWideChar(CP_UTF8, 0, (const char *)path, (int)length, NULL, 0);
    wchar_t *text = HeapAlloc(heap, HEAP_ZERO_MEMORY, ((size_t)count + 1) * sizeof *text);
    if (!text) { *refusal = ERROR_NOT_ENOUGH_MEMORY; return NULL; }
    MultiByteToWideChar(CP_UTF8, 0, (const char *)path, (int)length, text, count);
    if (!wcsncmp(text, L"\\\\?\\", 4)) return text;
    DWORD room = GetFullPathNameW(text, 0, NULL, NULL);
    wchar_t *whole = room ? HeapAlloc(heap, HEAP_ZERO_MEMORY, ((size_t)room + 8) * sizeof *whole) : NULL;
    if (!whole || !GetFullPathNameW(text, room, whole + 8, NULL)) {
        *refusal = whole || !room ? GetLastError() : ERROR_NOT_ENOUGH_MEMORY;
        drop(whole);
        drop(text);
        return NULL;
    }
    drop(text);
    int is_share = whole[8] == L'\\' && whole[9] == L'\\' && whole[10] != L'.';
    const wchar_t *before = is_share ? L"\\\\?\\UNC\\" : whole[8] == L'\\' ? L"" : L"\\\\?\\";
    size_t skipped = is_share ? 2 : 0, put = wcslen(before), rest = wcslen(whole + 8 + skipped);
    memmove(whole + put, whole + 8 + skipped, (rest + 1) * sizeof *whole);
    memcpy(whole, before, put * sizeof *whole);
    return whole;
}

static HANDLE open_folder_of(const wchar_t *path) {
    size_t length = wcslen(path);
    while (length && path[length - 1] != L'\\') length -= 1;
    wchar_t *folder = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, (length + 1) * sizeof *folder);
    if (!folder) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); return INVALID_HANDLE_VALUE; }
    memcpy(folder, path, length * sizeof *folder);
    HANDLE held = CreateFileW(folder, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    DWORD refusal = GetLastError();
    drop(folder);
    SetLastError(refusal);
    return held;
}

static uint32_t rename_open(HANDLE file, const wchar_t *to, int replaces) {
    size_t bytes = wcslen(to) * sizeof *to, size = offsetof(struct unbounded_rename, name) + bytes + sizeof *to;
    if (size > MAXDWORD) return ERROR_FILENAME_EXCED_RANGE;
    struct unbounded_rename *order = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, size);
    if (!order) return ERROR_NOT_ENOUGH_MEMORY;
    order->flags = replaces ? 3 : 0;
    order->length = (DWORD)bytes;
    memcpy(order->name, to, bytes);
    FILE_INFO_BY_HANDLE_CLASS class = replaces ? (FILE_INFO_BY_HANDLE_CLASS)22 : FileRenameInfo;
    uint32_t refusal = SetFileInformationByHandle(file, class, order, (DWORD)size) ? 0 : GetLastError();
    drop(order);
    return refusal;
}

static int is_unsupported(uint32_t refusal) { return refusal == ERROR_INVALID_FUNCTION || refusal == ERROR_NOT_SUPPORTED || refusal == ERROR_INVALID_PARAMETER; }

static uint64_t take_place(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length, int waits) {
    uint32_t refusal = 0;
    uint64_t answer;
    HANDLE folder = INVALID_HANDLE_VALUE, file = INVALID_HANDLE_VALUE;
    wchar_t *source = whole_path(from, from_length, &refusal), *target = source ? whole_path(to, to_length, &refusal) : NULL;
    if (!target) { drop(source); return refusal; }
    folder = open_folder_of(target);
    if (folder == INVALID_HANDLE_VALUE) { answer = GetLastError(); goto done; }
    file = CreateFileW(source, DELETE | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE || !FlushFileBuffers(file)) { answer = GetLastError(); goto done; }
    answer = rename_open(file, target, 1);
    if (is_unsupported((uint32_t)answer)) {
        CloseHandle(file);
        file = INVALID_HANDLE_VALUE;
        answer = MoveFileExW(source, target, MOVEFILE_REPLACE_EXISTING | (waits ? MOVEFILE_WRITE_THROUGH : 0)) ? 0 : GetLastError();
    } else if (!answer && waits && (!FlushFileBuffers(file) || !FlushFileBuffers(folder))) {
        answer = NOT_CONFIRMED | GetLastError();
    }
done:
    if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
    if (folder != INVALID_HANDLE_VALUE) CloseHandle(folder);
    drop(source);
    drop(target);
    return answer;
}

uint64_t sys_place_replace(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return take_place(from, from_length, to, to_length, 1); }
uint64_t sys_place_replace_in_turn(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) { return take_place(from, from_length, to, to_length, 0); }

static int is_beside(const wchar_t *path, const wchar_t *other) {
    const wchar_t *end = wcsrchr(path, L'\\'), *last = wcsrchr(other, L'\\');
    return end && last && end - path == last - other && !wcsncmp(path, other, (size_t)(end - path));
}
static uint64_t flush_folder_of(const wchar_t *path) {
    HANDLE folder = open_folder_of(path);
    uint64_t answer = folder != INVALID_HANDLE_VALUE && FlushFileBuffers(folder) ? 0 : NOT_CONFIRMED | GetLastError();
    if (folder != INVALID_HANDLE_VALUE) CloseHandle(folder);
    return answer;
}

uint64_t sys_place_keep(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length,
                        const uint8_t *previous, size_t previous_length) {
    uint32_t refusal = 0;
    wchar_t *source = whole_path(from, from_length, &refusal);
    wchar_t *target = source ? whole_path(to, to_length, &refusal) : NULL;
    wchar_t *saved = target ? whole_path(previous, previous_length, &refusal) : NULL;
    uint64_t answer = refusal;
    if (saved) {
        if (GetFileAttributesW(saved) != INVALID_FILE_ATTRIBUTES) {
            answer = ERROR_ALREADY_EXISTS;
        } else if (GetLastError() != ERROR_FILE_NOT_FOUND) {
            answer = GetLastError();
        } else if (ReplaceFileW(target, source, saved, 0, NULL, NULL)) {
            answer = flush_folder_of(target);
        } else {
            answer = GetLastError();
            if (answer == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2)
                MoveFileExW(saved, target, MOVEFILE_WRITE_THROUGH);
        }
    }
    drop(saved);
    drop(target);
    drop(source);
    return answer;
}

int32_t sys_place_can_add_file(const uint8_t *path, size_t length) {
    uint32_t refusal;
    wchar_t *name = whole_path(path, length, &refusal);
    if (!name) return 0;
    HANDLE folder = CreateFileW(name, FILE_ADD_FILE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                                NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    drop(name);
    if (folder == INVALID_HANDLE_VALUE) return 0;
    CloseHandle(folder);
    return 1;
}

int32_t sys_place_no_writers(const uint8_t *path, size_t length) {
    uint32_t refusal = 0;
    wchar_t *name = whole_path(path, length, &refusal);
    if (!name) return 0;
    HANDLE file = CreateFileW(name, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE,
                              NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    drop(name);
    if (file == INVALID_HANDLE_VALUE) return 0;
    CloseHandle(file);
    return 1;
}

uint64_t sys_place_rename_new(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) {
    uint32_t refusal = 0;
    uint64_t answer;
    wchar_t *source = whole_path(from, from_length, &refusal), *target = source ? whole_path(to, to_length, &refusal) : NULL;
    if (!target) { drop(source); return refusal; }
    answer = MoveFileExW(source, target, MOVEFILE_WRITE_THROUGH) ? 0 : GetLastError();
    if (!answer) answer = flush_folder_of(target);
    if (!answer && !is_beside(source, target)) answer = flush_folder_of(source);
    drop(source);
    drop(target);
    return answer;
}

uint64_t sys_place_sync_name(const uint8_t *path, size_t length) {
    uint32_t refusal = 0;
    wchar_t *target = whole_path(path, length, &refusal);
    if (!target) return refusal;
    uint64_t answer = flush_folder_of(target);
    drop(target);
    return (uint32_t)answer;
}

uint64_t sys_place_sync(const uint8_t *path, size_t length) {
    uint32_t refusal = 0;
    wchar_t *target = whole_path(path, length, &refusal);
    if (!target) return refusal;
    HANDLE folder = open_folder_of(target);
    if (folder == INVALID_HANDLE_VALUE) { refusal = GetLastError(); drop(target); return refusal; }
    HANDLE file = CreateFileW(target, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) refusal = GetLastError();
    else {
        refusal = FlushFileBuffers(file) && FlushFileBuffers(folder) ? 0 : GetLastError();
        CloseHandle(file);
    }
    CloseHandle(folder);
    drop(target);
    return refusal;
}

uint64_t sys_place_open(const uint8_t *path, size_t length, uint32_t alone, uint64_t *held) {
    uint32_t refusal = 0;
    wchar_t *target = whole_path(path, length, &refusal);
    if (!target) return refusal;
    DWORD share = alone ? FILE_SHARE_READ : FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    HANDLE file = CreateFileW(target, alone == 1 ? DELETE : GENERIC_READ | DELETE, share, NULL, OPEN_EXISTING, 0, NULL);
    refusal = file == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    drop(target);
    *held = (uint64_t)(uintptr_t)file;
    return refusal;
}

void sys_place_close(uint64_t held) { CloseHandle((HANDLE)(uintptr_t)held); }

uint64_t sys_place_rename_held(uint64_t held, const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length) {
    uint32_t refusal = 0;
    (void)from;
    (void)from_length;
    wchar_t *target = whole_path(to, to_length, &refusal);
    if (!target) return refusal;
    HANDLE folder = open_folder_of(target);
    if (folder == INVALID_HANDLE_VALUE) { refusal = GetLastError(); drop(target); return refusal; }
    uint64_t answer = rename_open((HANDLE)(uintptr_t)held, target, 0);
    if (!answer && !FlushFileBuffers(folder)) answer = NOT_CONFIRMED | GetLastError();
    else if (is_unsupported((uint32_t)answer)) answer = ERROR_NOT_SUPPORTED;
    CloseHandle(folder);
    drop(target);
    return answer;
}

uint64_t sys_place_delete_held(uint64_t held, const uint8_t *path, size_t length) {
    uint32_t refusal = 0;
    HANDLE file = (HANDLE)(uintptr_t)held;
    wchar_t *target = whole_path(path, length, &refusal);
    HANDLE folder = target ? open_folder_of(target) : INVALID_HANDLE_VALUE;
    if (target && folder == INVALID_HANDLE_VALUE) refusal = GetLastError();
    drop(target);
    if (folder == INVALID_HANDLE_VALUE) { CloseHandle(file); return refusal; }
    DWORD order = 3;
    refusal = SetFileInformationByHandle(file, (FILE_INFO_BY_HANDLE_CLASS)21, &order, sizeof order) ? 0 : GetLastError();
    CloseHandle(file);
    if (!refusal && !FlushFileBuffers(folder)) refusal = GetLastError();
    CloseHandle(folder);
    return refusal;
}

uint64_t sys_place_hide(const uint8_t *path, size_t length) {
    uint32_t refusal = 0;
    wchar_t *target = whole_path(path, length, &refusal);
    if (!target) return refusal;
    refusal = SetFileAttributesW(target, FILE_ATTRIBUTE_HIDDEN) ? 0 : GetLastError();
    drop(target);
    return refusal;
}

uint64_t sys_place_lock_open(const uint8_t *path, size_t length, uint32_t hidden, uint64_t *held) {
    uint32_t refusal = 0;
    wchar_t *target = whole_path(path, length, &refusal);
    if (!target) return refusal;
    HANDLE file = CreateFileW(target, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_ALWAYS, hidden ? FILE_ATTRIBUTE_HIDDEN : 0, NULL);
    refusal = file == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    drop(target);
    *held = (uint64_t)(uintptr_t)file;
    return refusal;
}

uint32_t sys_place_lock_take(uint64_t held, uint32_t waits, uint32_t *taken) {
    OVERLAPPED nothing = {0};
    *taken = 1;
    if (LockFileEx((HANDLE)(uintptr_t)held, LOCKFILE_EXCLUSIVE_LOCK | (waits ? 0 : LOCKFILE_FAIL_IMMEDIATELY), 0, MAXDWORD, MAXDWORD, &nothing)) return 0;
    uint32_t refusal = GetLastError();
    *taken = 0;
    return !waits && (refusal == ERROR_LOCK_VIOLATION || refusal == ERROR_IO_PENDING) ? 0 : refusal;
}

static volatile LONG64 staged;
uint64_t sys_place_stage_number(void) { return (uint64_t)InterlockedIncrement64(&staged) - 1; }
uint32_t sys_place_process(void) { return GetCurrentProcessId(); }
