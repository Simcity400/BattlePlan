#include <windows.h>
#include <ktmw32.h>
#include <wchar.h>

static int version_matches(const wchar_t *path, const wchar_t *field, const wchar_t *expected) {
    DWORD ignored;
    DWORD length = GetFileVersionInfoSizeW(path, &ignored);
    if (!length) return 0;
    void *info = HeapAlloc(GetProcessHeap(), 0, length);
    if (!info) return 0;
    int allowed = 0;
    WORD *translation;
    UINT bytes;
    if (GetFileVersionInfoW(path, 0, length, info) &&
        VerQueryValueW(info, L"\\VarFileInfo\\Translation", (void **)&translation, &bytes) &&
        bytes >= 2 * sizeof(WORD)) {
        wchar_t key[] = L"\\StringFileInfo\\00000000\\BattlePlanAtomicSetup";
        swprintf(key, ARRAYSIZE(key), L"\\StringFileInfo\\%04x%04x\\%ls",
                 (unsigned)translation[0], (unsigned)translation[1], field);
        wchar_t *value;
        UINT units;
        allowed = VerQueryValueW(info, key, (void **)&value, &units) &&
                  units == wcslen(expected) + 1 && !wcscmp(value, expected);
    }
    HeapFree(GetProcessHeap(), 0, info);
    return allowed;
}

/* The signed setup identifies its own file protocol. A version number or
   channel cannot tell us which older builds still replace files one by one. */
int update_setup_can_replace(const wchar_t *path) {
    return version_matches(path, L"BattlePlanAtomicSetup", L"1");
}

struct listing_field {
    const wchar_t *name;
    const wchar_t *value;
    enum { LEADS_HERE, SAYS_PUBLISHER, SAYS_NAME, SAYS_VERSION } kind;
};

/* Which values are missing, if the entry is this folder's. Every path that is
   left has to lead here and at least one has to be left. The name, publisher
   and version fit any copy, so they prove nothing. PATH bookkeeping survives a
   removal and is no entry. Values that are there are never written over. */
static LSTATUS find_gaps(HKEY key, const struct listing_field *fields, size_t count, unsigned *gaps) {
    int leads_here = 0, left = 0;
    *gaps = 0;
    for (size_t i = 0; i < count; ++i) {
        const wchar_t *wanted = fields[i].value;
        DWORD bytes = (DWORD)((wcslen(wanted) + ARRAYSIZE(L"BattlePlan (Nightly)")) * sizeof(wchar_t));
        wchar_t *actual = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, bytes);
        if (!actual) return ERROR_OUTOFMEMORY;
        LSTATUS result = RegGetValueW(key, NULL, fields[i].name, RRF_RT_REG_SZ, NULL, actual, &bytes);
        int read = result == ERROR_SUCCESS;
        int gap = result == ERROR_FILE_NOT_FOUND || (read && !actual[0]);
        int same = read && !_wcsicmp(actual, wanted);
        /* The other channel can have been installed here before. */
        int channel = read && fields[i].kind == SAYS_NAME && !wcsncmp(actual, L"BattlePlan", 10);
        HeapFree(GetProcessHeap(), 0, actual);
        if (gap) {
            *gaps |= 1u << i;
            continue;
        }
        if (!read && result != ERROR_MORE_DATA) return result;
        left = 1;
        if (!same && !channel && fields[i].kind != SAYS_VERSION) return ERROR_INVALID_OWNER;
        if (fields[i].kind == LEADS_HERE) leads_here = 1;
    }
    return leads_here || !left ? ERROR_SUCCESS : ERROR_INVALID_OWNER;
}

static LSTATUS set_field(HKEY key, const wchar_t *name, const wchar_t *value) {
    return RegSetValueExW(key, name, 0, REG_SZ, (const BYTE *)value, (DWORD)((wcslen(value) + 1) * sizeof(wchar_t)));
}

static LSTATUS restore_listing(const wchar_t *path, const wchar_t *program, const wchar_t *uninstaller,
                               const wchar_t *version, const struct listing_field *fields, size_t count) {
    HKEY key;
    unsigned gaps = 0;
    LSTATUS result = RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_QUERY_VALUE | KEY_WOW64_64KEY, &key);
    if (result == ERROR_SUCCESS) {
        result = find_gaps(key, fields, count, &gaps);
        RegCloseKey(key);
        if (result != ERROR_SUCCESS || !gaps) return result;
    } else if (result != ERROR_FILE_NOT_FOUND) {
        return result;
    }
    /* A process that began before an update may still be running. Only the
       installed version may speak for the installation. */
    if (!update_setup_can_replace(uninstaller) || !version_matches(program, L"ProductVersion", version))
        return ERROR_SUCCESS;

    HANDLE tx = CreateTransaction(NULL, NULL, 0, 0, 0, 0, NULL);
    if (tx == INVALID_HANDLE_VALUE) return (LSTATUS)GetLastError();
    int installed = 0;
    result = RegCreateKeyTransactedW(HKEY_CURRENT_USER, path, 0, NULL, 0,
                KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY, NULL, &key, NULL, tx, NULL);
    if (result == ERROR_SUCCESS) {
        result = find_gaps(key, fields, count, &gaps);
        for (size_t i = 0; result == ERROR_SUCCESS && i < count; ++i)
            if (gaps & (1u << i)) result = set_field(key, fields[i].name, fields[i].value);
        if (result == ERROR_SUCCESS && gaps == (1u << count) - 1) {
            DWORD one = 1;
            result = RegSetValueExW(key, L"NoModify", 0, REG_DWORD, (BYTE *)&one, sizeof(one));
            if (result == ERROR_SUCCESS)
                result = RegSetValueExW(key, L"NoRepair", 0, REG_DWORD, (BYTE *)&one, sizeof(one));
        }
        LSTATUS closed = RegCloseKey(key);
        if (result == ERROR_SUCCESS) result = closed;
        /* Our writes now keep every other setup from committing the entry, and
           setup commits it with its files. What is installed here stays until
           we are done, so ask once more. */
        installed = update_setup_can_replace(uninstaller) && version_matches(program, L"ProductVersion", version);
    }
    if (result == ERROR_SUCCESS && gaps && installed) {
        if (!CommitTransaction(tx)) result = (LSTATUS)GetLastError();
    } else {
        RollbackTransaction(tx);
    }
    CloseHandle(tx);
    return result;
}

DWORD update_repair_registration(const wchar_t *key, const wchar_t *folder,
                                 const wchar_t *name, const wchar_t *version) {
    size_t room = wcslen(folder) + ARRAYSIZE(L"\"\\uninstall.exe\" /S");
    wchar_t *remove = HeapAlloc(GetProcessHeap(), 0, 5 * room * sizeof(wchar_t));
    if (!remove) return ERROR_OUTOFMEMORY;
    wchar_t *command = remove + room, *silent = command + room, *icon = silent + room, *program = icon + room;
    swprintf(remove, room, L"%ls\\uninstall.exe", folder);
    swprintf(command, room, L"\"%ls\"", remove);
    swprintf(silent, room, L"%ls /S", command);
    swprintf(program, room, L"%ls\\battleplan.exe", folder);
    swprintf(icon, room, L"\"%ls\",0", program);
    const struct listing_field fields[] = {
        {L"InstallLocation", folder, LEADS_HERE}, {L"UninstallString", command, LEADS_HERE},
        {L"QuietUninstallString", silent, LEADS_HERE}, {L"DisplayIcon", icon, LEADS_HERE},
        {L"Publisher", L"BattlePlan", SAYS_PUBLISHER}, {L"DisplayName", name, SAYS_NAME},
        {L"DisplayVersion", version, SAYS_VERSION}
    };
    LSTATUS result = restore_listing(key, program, remove, version, fields, ARRAYSIZE(fields));
    HeapFree(GetProcessHeap(), 0, remove);
    return (DWORD)result;
}
