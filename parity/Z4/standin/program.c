#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>

enum { NOBODY, SOMEBODY = 23 };
typedef struct State { LONG magic, process, hour, paused, speed, crashes_in, session, save, leaves, player, by_people, dll, stands, jumps, turns, slower; LONGLONG here; } State;
static State *state;
static HMODULE collector;
static wchar_t typed[32];
static size_t letters;
static int console, deaf, stubborn, closing;
__asm__(".text\n.globl standin_sites\n.ascii \"Z4STANDINSITES!!\"\nstandin_sites:\n.fill 131072,1,0x90\n");

static void crash(void) {
    static wchar_t folder[MAX_PATH * 2], reporter[] = L"ping.exe -n 90 127.0.0.1";
    const wchar_t *from = wcsstr(GetCommandLineW(), L"-userdir=");
    size_t n = 0;
    if (!from) return;
    for (from += 9; *from && *from != L'"' && n < MAX_PATH; from++) folder[n++] = *from;
    wcscpy(folder + n, L"\\crashes");
    CreateDirectoryW(folder, NULL);
    wcscpy(folder + n, L"\\crashes\\standin_crash");
    CreateDirectoryW(folder, NULL);
    STARTUPINFOW start = {.cb = sizeof start};
    PROCESS_INFORMATION made;
    CreateProcessW(NULL, reporter, NULL, NULL, FALSE, CREATE_NO_WINDOW, NULL, NULL, &start, &made);
    TerminateProcess(GetCurrentProcess(), 0xC0000005);
}

static void write_trace(void);
static LRESULT CALLBACK heard(HWND window, UINT message, WPARAM what, LPARAM more) {
    static ULONGLONG crashes_at;
    if (message == WM_CHAR && console && iswalpha((wint_t)what) && letters + 1 < ARRAYSIZE(typed)) typed[letters++] = (wchar_t)what;
    if (message == WM_KEYDOWN && what == VK_OEM_3) {
        if (deaf) deaf--; else console = !console;
        letters = 0;
        return 0;
    }
    if (message == WM_KEYDOWN && console) {
        typed[letters] = 0;
        if (what == VK_RETURN && !wcscmp(typed, L"observe") && !stubborn) state->player = NOBODY;
        if (what == VK_RETURN && !wcscmp(typed, L"tagUSA")) state->player = SOMEBODY;
        if (what == VK_RETURN) letters = 0;
        return 0;
    }
    if (message == WM_KEYDOWN) {
        if (what == VK_SPACE) state->paused = !state->paused;
        if (what == VK_ADD && state->speed < 4) { state->speed++; state->turns++; }
        if (what == VK_SUBTRACT && state->speed > 0) { state->speed--; state->turns++; }
        if (what == VK_ADD || what == VK_SUBTRACT) SetTimer(window, 1, state->speed == 0 ? 250 : 10, NULL);
        return 0;
    }
    if (message == WM_TIMER) {
        if (!state->paused && state->hour && !state->stands) { Sleep((DWORD)state->slower); state->hour += 1 + state->jumps; state->by_people += state->player != NOBODY; }
        if (closing && --closing == 0) PostQuitMessage(0);
        if (state->crashes_in && !crashes_at) crashes_at = GetTickCount64() + (ULONGLONG)state->crashes_in;
        if (crashes_at && GetTickCount64() >= crashes_at) crash();
        if (state->leaves) PostQuitMessage(0);
        if (state->dll && !collector) {
            collector = LoadLibraryW(L"collector.dll");
            write_trace();
        }
        if (!state->dll && collector) { FreeLibrary(collector); collector = NULL; }
        return 0;
    }
    if (message == WM_CLOSE) { if (!closing) closing = 70; return 0; }
    return DefWindowProcW(window, message, what, more);
}

/* The trace belongs to whoever opens it first, as in the real collector. */
static void write_trace(void) {
    static wchar_t path[MAX_PATH * 2];
    if (!GetEnvironmentVariableW(L"BATTLEPLAN_TRACE", path, ARRAYSIZE(path))) return;
    HANDLE file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD written;
    if (file == INVALID_HANDLE_VALUE) return;
    WriteFile(file, "the game's own", 14, &written, NULL);
    CloseHandle(file);
}

static int pretend(HINSTANCE self) {
    HANDLE map = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 4096, L"Local\\z4_standin");
    if (!map || !(state = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, 4096))) return 3;
    *state = (State){.magic = 0x5A34, .process = (LONG)GetCurrentProcessId(), .hour = 61000000, .paused = 1, .speed = 2, .session = 1, .save = 1, .player = SOMEBODY, .here = (LONGLONG)(ULONG_PTR)state};
    static wchar_t fault[64];
    GetEnvironmentVariableW(L"STANDIN_FAULT", fault, ARRAYSIZE(fault));
    deaf = !wcscmp(fault, L"deaf");
    stubborn = !wcscmp(fault, L"stubborn");
    WNDCLASSW kind = {.lpfnWndProc = heard, .hInstance = self, .lpszClassName = L"z4_standin"};
    RegisterClassW(&kind);
    HWND window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, kind.lpszClassName, L"A stand-in of BattlePlan's tests, not the game", WS_OVERLAPPEDWINDOW, -4000, -4000, 700, 520, NULL, NULL, self, NULL);
    ShowWindow(window, SW_SHOWNOACTIVATE);
    SetTimer(window, 1, 10, NULL);
    MSG message;
    for (ULONGLONG end = GetTickCount64() + 900000; GetTickCount64() < end && GetMessageW(&message, NULL, 0, 0) > 0;) { TranslateMessage(&message); DispatchMessageW(&message); }
    return 0;
}

static int act(const wchar_t *self) {
    static wchar_t line[32768], python[MAX_PATH * 2], roles[MAX_PATH * 2];
    const wchar_t *rest = GetCommandLineW();
    if (!GetEnvironmentVariableW(L"STANDIN_PYTHON", python, ARRAYSIZE(python)) || !GetEnvironmentVariableW(L"STANDIN_ROLES", roles, ARRAYSIZE(roles))) return 3;
    if (*rest == L'"') { rest = wcschr(rest + 1, L'"'); rest = rest ? rest + 1 : L""; } else while (*rest && *rest != L' ') rest++;
    swprintf(line, ARRAYSIZE(line), L"\"%ls\" -B \"%ls\" \"%ls\"%ls", python, roles, self, rest);
    HANDLE job = CreateJobObjectW(NULL, NULL);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {0};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof limits);
    STARTUPINFOW start = {.cb = sizeof start};
    start.dwFlags = STARTF_USESTDHANDLES;
    start.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    start.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    start.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION child;
    DWORD code = 4;
    if (!CreateProcessW(NULL, line, NULL, NULL, TRUE, CREATE_SUSPENDED | CREATE_NO_WINDOW, NULL, NULL, &start, &child)) return 4;
    AssignProcessToJobObject(job, child.hProcess);
    ResumeThread(child.hThread);
    WaitForSingleObject(child.hProcess, INFINITE);
    GetExitCodeProcess(child.hProcess, &code);
    return (int)code;
}

int WINAPI wWinMain(HINSTANCE self, HINSTANCE none, PWSTR words, int show) {
    static wchar_t path[MAX_PATH * 2];
    (void)none; (void)words; (void)show;
    GetModuleFileNameW(NULL, path, ARRAYSIZE(path));
    const wchar_t *name = wcsrchr(path, L'\\');
    return name && !_wcsicmp(name + 1, L"hoi4.exe") ? pretend(self) : act(path);
}
