#include "scenarios.h"
#include <psapi.h>

// A game in which a recorder that stopped has left its collector, for blood/parity/recorder-app/take_over.py: a program called hoi4.exe that plays on
// until the file `ends` lies in the folder. The session lies in FOLDER\sessions\1, as a recorder finds it, and `dll` may be any other than the one that comes after it.
static std::vector<std::wstring> collectors() {
    HMODULE modules[1024];
    DWORD size;
    std::vector<std::wstring> found;
    if (!K32EnumProcessModules(GetCurrentProcess(), modules, sizeof modules, &size)) return found;
    for (DWORD i = 0; i < size / sizeof *modules; i++) {
        wchar_t name[MAX_PATH * 4];
        if (!GetModuleFileNameW(modules[i], name, ARRAYSIZE(name))) continue;
        std::wstring path = name;
        if (path.size() > 14 && !_wcsicmp(path.c_str() + path.size() - 14, L"\\collector.dll")) found.push_back(path);
    }
    return found;
}
void left() {
    Recorder r(dll, folder);
    r.session = folder + L"\\sessions\\1";
    r.bin = r.session + L"\\bin";
    CreateDirectoryW((folder + L"\\sessions").c_str(), nullptr);
    check(r.attach(), "ready: %s", r.file(L"bin\\collector.error.txt").c_str());
    printf("LEFT\n");
    uint64_t hours = 0, asked = 0, others = 0;
    size_t most = 1;
    while (GetFileAttributesW((folder + L"\\ends").c_str()) == INVALID_FILE_ATTRIBUTES) {
        play_hour();
        hours++;
        if (!asked && WaitForSingleObject(r.detach, 0) == WAIT_OBJECT_0) asked = hours;
        if (hours % 8 == 0) {
            auto now = collectors();
            most = max(most, now.size());
            for (auto &path : now) others += _wcsicmp(path.c_str(), (r.bin + L"\\collector.dll").c_str()) != 0;
        }
        Sleep(10);
    }
    bool has_left = WaitForSingleObject(r.done, 0) == WAIT_OBJECT_0;
    if (!has_left) r.leave();
    Recording recording = read_recording(r.replay);
    uint64_t frames = 0, holes = 0, lost = 0;
    for (auto &session : recording.sessions) for (size_t i = 0; i < session.frames.size(); i++) {
        auto &f = session.frames[i];
        frames += !f.loaded;
        lost += f.lost_before;
        if (i && f.hour != session.frames[i - 1].hour + 1) holes++;
    }
    printf("PLAYED %llu ASKED %llu READ %llu SESSIONS %zu HOLES %llu LOST %llu LEFT-BY-ITSELF %d OTHERS %llu AT-ONCE %zu STILL-THERE %zu\n", hours, asked, frames, recording.sessions.size(), holes, lost, has_left, others, most, collectors().size());
}
// The same game without a collector: the first recorder comes to it.
void bare() {
    uint64_t hours = 0;
    size_t most = 0;
    std::map<std::wstring, bool> seen;
    printf("BARE\n");
    while (GetFileAttributesW((folder + L"\\ends").c_str()) == INVALID_FILE_ATTRIBUTES) {
        play_hour();
        if (++hours % 8 == 0) {
            auto now = collectors();
            most = max(most, now.size());
            for (auto &path : now) seen[path] = true;
        }
        Sleep(10);
    }
    printf("PLAYED %llu CAME %zu AT-ONCE %zu STILL-THERE %zu\n", hours, seen.size(), most, collectors().size());
}
