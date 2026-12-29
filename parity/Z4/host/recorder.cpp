#include "recorder.h"
#include <bcrypt.h>
#include <psapi.h>

bool has_every_unit;
static std::wstring long_form(const std::wstring &path) {
    if (path.size() >= 4 && path[0] == L'\\' && path[1] == L'\\' && (path[2] == L'?' || path[2] == L'.') && path[3] == L'\\') return path;
    DWORD room = GetFullPathNameW(path.c_str(), 0, nullptr, nullptr);
    while (room > 0) {
        std::wstring full(room, L'\0');
        DWORD got = GetFullPathNameW(path.c_str(), room, full.data(), nullptr);
        if (got == 0) break;
        if (got >= room) { room = got; continue; }
        full.resize(got);
        if (full.size() >= 2 && full[0] == L'\\' && full[1] == L'\\') return L"\\\\?\\UNC\\" + full.substr(2);
        return L"\\\\?\\" + full;
    }
    return path;
}
static std::wstring plain_form(const std::wstring &path) {
    if (path.size() >= 8 && !_wcsnicmp(path.c_str(), L"\\\\?\\UNC\\", 8)) return L"\\\\" + path.substr(8);
    if (path.size() >= 4 && !wcsncmp(path.c_str(), L"\\\\?\\", 4)) return path.substr(4);
    return path;
}
static void make_dirs(const std::wstring &path) {
    std::wstring full = long_form(path);
    size_t start = full.size() >= 7 && full[4] != L'\\' && full[5] == L':' && full[6] == L'\\' ? 7 : 0;
    for (size_t pos = start; (pos = full.find(L'\\', pos)) != std::wstring::npos; pos++) CreateDirectoryW(full.substr(0, pos).c_str(), nullptr);
    CreateDirectoryW(full.c_str(), nullptr);
}
static std::wstring self_path() { wchar_t path[MAX_PATH * 4]; GetModuleFileNameW(nullptr, path, ARRAYSIZE(path)); return path; }
void write_file(const std::wstring &path, const void *bytes, size_t length) {
    FILE *f = _wfopen(long_form(path).c_str(), L"wb");
    if (!f) { printf("FAIL the test can't write %ls\n", path.c_str()); ExitProcess(3); }
    fwrite(bytes, 1, length, f);
    fclose(f);
}
static std::string read_file(const std::wstring &path) {
    FILE *f = _wfsopen(long_form(path).c_str(), L"rb", 0x40);
    std::string all;
    if (!f) return all;
    char part[65536];
    for (size_t n; (n = fread(part, 1, sizeof part, f)) != 0;) all.append(part, n);
    fclose(f);
    return all;
}
static uint32_t crc32(const uint8_t *bytes, size_t length) {
    uint32_t crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
static std::string utf8(const std::wstring &text) { std::string out(text.size() * 3, 0); out.resize(WideCharToMultiByte(CP_UTF8, 0, text.data(), (int)text.size(), out.data(), (int)out.size(), nullptr, nullptr)); return out; }
static std::string quoted(const std::wstring &text) { std::string out = "\""; for (char c : utf8(text)) { if (c == '\\') out += '\\'; out += c; } return out + "\""; }
static uint64_t process_start() { FILETIME created, a, b, c; GetProcessTimes(GetCurrentProcess(), &created, &a, &b, &c); return (uint64_t)created.dwHighDateTime << 32 | created.dwLowDateTime; }

struct Bytes {
    std::string all;
    template <class T> void put(T value) { all.append((const char *)&value, sizeof value); }
    void text(const char *value) { put((uint32_t)strlen(value)); all += value; }
    void digest(const uint8_t *value) { all.append((const char *)value, 32); }
};
struct Hashed { uint8_t digest[32]; uint64_t size; };
static Hashed hash_file(const std::wstring &path) {
    std::string bytes = read_file(path);
    Hashed h{{}, bytes.size()};
    BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0, (uint8_t *)bytes.data(), (ULONG)bytes.size(), h.digest, 32);
    return h;
}

Recorder::Recorder(std::wstring dll, const std::wstring &folder, bool go_on) : dll(std::move(dll)), replay(folder + L"\\replays") {
    make_dirs(folder);
    make_dirs(replay);
    if (!go_on) DeleteFileW(long_form(replay + L"\\proof.recording").c_str());
    session = folder + L"\\session";
    bin = session + L"\\bin";
}
Recorder::~Recorder() { close(); }
void Recorder::close() {
    for (HANDLE *event : {&ready, &detach, &done, &idle}) { if (*event) CloseHandle(*event); *event = nullptr; }
}

bool Recorder::come_back() {
    close();
    auto event = [&](const wchar_t *name) { return OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, (prefix + name).c_str()); };
    ready = event(L"ready"); detach = event(L"detach"); done = event(L"done"); idle = event(L"idle");
    return ready && detach && done && idle;
}

/* A folder as the real recorder names it. In this form Windows takes no slash for a separator. */

void Recorder::prepare(Lies lies) {
    static uint32_t nonce;
    close();
    make_dirs(session);
    make_dirs(bin);
    for (const wchar_t *name : {L"collector.error.txt", L"collector.resident.txt", L"collector.cancel"}) DeleteFileW(long_form(bin + L"\\" + name).c_str());
    DeleteFileW(long_form(session + L"\\status.json").c_str());
    if (!wait_until([&] { return CopyFileW(long_form(dll).c_str(), long_form(bin + L"\\collector.dll").c_str(), FALSE) != 0; })) { printf("FAIL the test can't copy the DLL: %lu\n", GetLastError()); ExitProcess(3); }
    uint64_t start = process_start() + lies.start, frequency;
    QueryPerformanceFrequency((LARGE_INTEGER *)&frequency);
    uint32_t process = lies.process ? lies.process : GetCurrentProcessId();
    prefix = L"Local\\BattlePlan." + std::to_wstring(start) + L"." + std::to_wstring(GetCurrentProcessId()) + L"-" + std::to_wstring(++nonce) + L".";
    auto event = [&](const wchar_t *name) { return CreateEventW(nullptr, TRUE, FALSE, (prefix + name).c_str()); };
    ready = event(L"ready"); detach = event(L"detach"); done = event(L"done"); idle = event(L"idle");
    SetEvent(idle);

    uint8_t witness[256] = "H4OOM";
    witness[8] = 1;
    memcpy(witness + 16, &start, 8);
    memcpy(witness + 24, &start, 8);
    uint32_t sum = crc32(witness, 252) ^ lies.witness;
    memcpy(witness + 252, &sum, 4);
    write_file(session + L"\\collector-failure.bin", witness, sizeof witness);

    static const Hashed game = hash_file(self_path());
    static const Hashed collector = hash_file(this->dll);
    static const uint8_t some[32] = {1, 2, 3};
    Bytes head;
    head.put(start); head.put(process); head.put(start); head.put(frequency);
    head.put((uint8_t)lies.boundary); head.put(lies.mode);
    head.text("1.2.3.4"); head.digest(lies.game ? some : game.digest); head.put(game.size); head.digest(some);
    head.put((uint32_t)1); head.text("dlc001"); head.digest(some); head.put((uint8_t)1); head.text("abcd");
    head.put((uint32_t)1); head.text("2819901234"); head.text("A mod"); head.text("1.0"); head.digest(some);
    head.put((uint32_t)1); head.text("l_english"); head.text("0.0.0"); head.digest(lies.collector ? some : collector.digest); head.put((uint8_t)0);
    std::string bytes;
    for (uint8_t b : head.all) bytes += (bytes.empty() ? "" : ",") + std::to_string(b);
    std::string fault = lies.fault ? std::string("{\"phase\":\"") + lies.fault + "\",\"ordinal\":" + std::to_string(lies.ordinal) + "}" : "null";
    std::wstring out_dir = lies.verbatim ? long_form(session) : session;
    std::wstring rep_dir = lies.verbatim ? long_form(replay) : replay;
    std::wstring cancel_path = (lies.verbatim ? long_form(bin) : bin) + L"\\collector.cancel";
    /* What `lay_content` has mounted. */
    std::string content = lies.content ? lies.content : "\"content_order_notes\":[],\"expected_mounts\":[\"M:/mods/a\",\"M:/game/dlc/dlc001\",\"M:/game\"],\"mount_layers\":[{\"mod\":\"2819901234\"},{\"dlc\":\"dlc001\"},null],\"mod_descriptors\":[\"a.mod\"]";
    std::string json = "{\"session_id\":" + std::to_string(start) + ",\"output_dir\":" + quoted(out_dir) + ",\"replay_dir\":" + quoted(rep_dir) + ",\"session_start\":[" + bytes + "],\"ready_event\":" + quoted(prefix + L"ready")
        + ",\"detach_event\":" + quoted(prefix + L"detach") + ",\"done_event\":" + quoted(prefix + L"done") + ",\"idle_event\":" + quoted(prefix + L"idle") + ",\"cancel_file\":" + quoted(cancel_path)
        + "," + content + ",\"game_score\":true,\"operation_outcomes\":true,\"politics_capture\":false,"
          "\"scripted_maps\":{\"victory_point\":" + (lies.points ? "true" : "false") + ",\"sharing_roster\":false,\"all_controllers\":false,\"controller_states\":[1,2]},\"without_history\":[],\"alloc_fault\":" + fault + (lies.sampler ? ",\"worker_sampler\":\"x\"}" : "}");
    write_file(bin + L"\\collector.json", json.data(), json.size());
    if (lies.cancel) write_file(bin + L"\\collector.cancel", "", 0);
}

static HMODULE find_module(HANDLE process, const std::wstring &path) {
    HMODULE modules[1024];
    DWORD size;
    std::wstring wanted = plain_form(path);
    if (!K32EnumProcessModules(process, modules, sizeof modules, &size)) return nullptr;
    for (DWORD i = 0; i < size / sizeof *modules; i++) {
        wchar_t name[MAX_PATH * 4];
        if (K32GetModuleFileNameExW(process, modules[i], name, ARRAYSIZE(name)) && !_wcsicmp(plain_form(name).c_str(), wanted.c_str())) return modules[i];
    }
    return nullptr;
}

static int inject_from_outside(DWORD id, const wchar_t *path) {
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ | SYNCHRONIZE | PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_WRITE, FALSE, id);
    size_t size = (wcslen(path) + 1) * sizeof *path, written = 0;
    void *remote = VirtualAllocEx(process, nullptr, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!remote || !WriteProcessMemory(process, remote, path, size, &written)) return 1;
    auto loader = (uint8_t *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "LoadLibraryW");
    HMODULE owner;
    wchar_t owner_path[MAX_PATH * 4];
    GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const wchar_t *)loader, &owner);
    GetModuleFileNameW(owner, owner_path, ARRAYSIZE(owner_path));
    auto theirs = (uint8_t *)find_module(process, owner_path);
    if (!theirs) return 2;
    HANDLE thread = CreateRemoteThread(process, nullptr, 0, (LPTHREAD_START_ROUTINE)(theirs + (loader - (uint8_t *)owner)), remote, 0, nullptr);
    if (!thread || WaitForSingleObject(thread, 60000) != WAIT_OBJECT_0) return 3;
    VirtualFreeEx(process, remote, 0, MEM_RELEASE);
    int code = find_module(process, path) ? 0 : 4;
    CloseHandle(thread);
    CloseHandle(process);
    return code;
}
int serve_injections(DWORD id) {
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE), out = GetStdHandle(STD_OUTPUT_HANDLE);
    static wchar_t path[MAX_PATH * 4];
    DWORD length, written;
    while (ReadFile(in, path, sizeof path, &length, nullptr) && length) {
        int code = inject_from_outside(id, path);
        if (code) code |= (int)(GetLastError() << 8);
        if (!WriteFile(out, &code, sizeof code, &written, nullptr)) break;
    }
    return 0;
}
// Whoever looks for games takes every hoi4.exe for one, so what loads the DLL into a program of that name has another.
static std::wstring loader_path() {
    std::wstring own = self_path(), folder = own.substr(0, own.rfind(L'\\') + 1), loader = folder + L"loader.exe";
    return !_wcsicmp(own.c_str() + folder.size(), L"hoi4.exe") && CopyFileW(own.c_str(), loader.c_str(), FALSE) ? loader : own;
}
struct Helper {
    HANDLE orders = nullptr, answers = nullptr, process = nullptr;
    DWORD error = 0;
    Helper() {
        SECURITY_ATTRIBUTES inherited{sizeof inherited, nullptr, TRUE};
        STARTUPINFOW start{};
        start.cb = sizeof start;
        start.dwFlags = STARTF_USESTDHANDLES;
        if (!CreatePipe(&start.hStdInput, &orders, &inherited, 1 << 16) || !CreatePipe(&answers, &start.hStdOutput, &inherited, 1 << 16)) return;
        SetHandleInformation(orders, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(answers, HANDLE_FLAG_INHERIT, 0);
        std::wstring line = L"\"" + loader_path() + L"\" inject " + std::to_wstring(GetCurrentProcessId());
        PROCESS_INFORMATION child;
        for (int tries = 0; tries < 5 && !process; tries++) {
            if (CreateProcessW(nullptr, line.data(), nullptr, nullptr, TRUE, 0, nullptr, nullptr, &start, &child)) { CloseHandle(child.hThread); process = child.hProcess; }
            else { error = GetLastError(); Sleep(50); }
        }
        CloseHandle(start.hStdInput);
        CloseHandle(start.hStdOutput);
    }
    int inject(const std::wstring &path) {
        DWORD done, code = 9;
        if (!WriteFile(orders, path.c_str(), (DWORD)(path.size() + 1) * sizeof *path.c_str(), &done, nullptr) || !ReadFile(answers, &code, sizeof code, &done, nullptr) || done != sizeof code) {
            DWORD ended = 0;
            if (process) WaitForSingleObject(process, 5000), GetExitCodeProcess(process, &ended);
            printf("INFO the program that loads it is gone: started %d, error %lu, ended with %lx, the pipe says %lu\n", process != nullptr, error, ended, GetLastError());
            return 9;
        }
        return (int)code;
    }
};
bool Recorder::inject() {
    static Helper helper;
    std::wstring raw = bin + L"\\collector.dll";
    std::wstring path = raw.size() >= 256 ? long_form(raw) : raw;
    int code = helper.inject(path);
    if (code) printf("INFO loading it from another process failed in step %d, with error %d\n", code & 0xff, code >> 8);
    module = GetModuleHandleW(path.c_str());
    if (!module) module = GetModuleHandleW(raw.c_str());
    rehearse = module ? (decltype(rehearse))GetProcAddress(module, "core_rehearse") : nullptr;
    reached = module ? (decltype(reached))GetProcAddress(module, "core_reached") : nullptr;
    look_at = module ? (decltype(look_at))GetProcAddress(module, "core_look") : nullptr;
    // Those that ship have no such places, and are asked for nothing. The build with every unit has other hooks.
    auto shape = look_at ? (uint32_t (*)())GetProcAddress(module, "core_shape") : nullptr;
    uint32_t ours = HOOKS | PLACES << 8 | (uint32_t)sizeof(Look) << 16, its = shape ? shape() : 0;
    if (look_at && (its >> 16 != ours >> 16 || (its != ours && !has_every_unit))) { printf("FAIL the DLL and this game aren't of one tree: %x and %x\n", its, ours); ExitProcess(4); }
    stopped_at = module ? (const void *)GetProcAddress(module, "core_stopped") : nullptr;
    return code == 0;
}
bool Recorder::wait_ready(DWORD patience) {
    bool failed = false;
    return wait_until([&] { return WaitForSingleObject(ready, 0) == WAIT_OBJECT_0 || (failed = !file(L"bin\\collector.error.txt").empty()); }, patience) && !failed;
}
bool Recorder::wait_gone(DWORD patience) {
    look_at = nullptr; rehearse = nullptr; reached = nullptr;
    module = nullptr;
    std::wstring raw = bin + L"\\collector.dll";
    std::wstring extended = long_form(raw);
    return wait_until([&] { return !GetModuleHandleW(raw.c_str()) && !GetModuleHandleW(extended.c_str()); }, patience);
}
bool Recorder::has_stopped() const {
    uint32_t stopped = 0;
    SIZE_T read;
    return !ReadProcessMemory(GetCurrentProcess(), stopped_at, &stopped, sizeof stopped, &read) || stopped != 0;
}
bool Recorder::is_folder_free() const {
    HANDLE lock = CreateFileW(long_form(replay + L"\\finalize.lock").c_str(), GENERIC_WRITE, 0, nullptr, OPEN_ALWAYS, 0, nullptr);
    if (lock == INVALID_HANDLE_VALUE) return false;
    CloseHandle(lock);
    return true;
}
std::string Recorder::file(const wchar_t *name) const { return read_file(session + L"\\" + name); }
std::string Recorder::status() const { return file(L"status.json"); }

struct Cursor {
    const uint8_t *at, *end;
    bool ok = true;
    template <class T> T take() { T value{}; if ((size_t)(end - at) < sizeof value) { ok = false; at = end; } else { memcpy(&value, at, sizeof value); at += sizeof value; } return value; }
};
static Frame read_frame(Cursor &c) {
    Frame f;
    f.hour = c.take<int32_t>(); f.lost_before = c.take<uint64_t>(); f.placement = c.take<uint32_t>();
    uint32_t flags = c.take<uint32_t>();
    f.carried = flags & 1; f.forts_carried = flags >> 1 & 1; f.knows_names = flags >> 2 & 1; f.loaded = flags >> 3 & 1; f.other_picture = flags >> 4 & 1; f.late = flags >> 5 & 1; f.halfway = flags >> 6 & 1;
    f.world = c.take<uint64_t>();
    for (auto *rows : {&f.changed, &f.forts}) for (uint32_t n = c.take<uint32_t>(); n && c.ok; n--) { Row r; r.row = c.take<uint32_t>(); r.stock = c.take<int64_t>(); r.mirror = c.take<int64_t>(); rows->push_back(r); }
    for (uint32_t n = c.take<uint32_t>(); n && c.ok; n--) f.events.push_back(c.take<Event>());
    for (uint32_t n = c.take<uint32_t>(); n && c.ok; n--) {
        uint32_t row = c.take<uint32_t>(), length = c.take<uint32_t>();
        if (length > (size_t)(c.end - c.at)) { c.ok = false; break; }
        f.names.emplace_back(row, std::string((const char *)c.at, length));
        c.at += length;
    }
    return f;
}
Recording read_recording(const std::wstring &replay) {
    std::string all = read_file(replay + L"\\proof.recording");
    Recording r;
    Cursor c{(const uint8_t *)all.data(), (const uint8_t *)all.data() + all.size()};
    while (c.at < c.end) {
        uint32_t length = c.take<uint32_t>(), inverted = c.take<uint32_t>();
        if (!c.ok || inverted != ~length || length + 4ull > (size_t)(c.end - c.at)) { r.whole = false; break; }
        Cursor record{c.at, c.at + length};
        c.at += length;
        if (c.take<uint32_t>() != crc32(record.at, length)) { r.whole = false; break; }
        uint32_t kind = record.take<uint32_t>();
        if (kind == 1) { r.sessions.emplace_back(); r.sessions.back().first_number = record.take<uint64_t>(); r.sessions.back().id = record.take<uint64_t>(); }
        if (r.sessions.empty()) { r.whole = false; break; }
        Session &s = r.sessions.back();
        if (kind == 2) s.frames.push_back(read_frame(record));
        if (kind == 3) { s.ended = true; s.next_number = record.take<uint64_t>(); s.hours = record.take<uint64_t>(); s.lost = record.take<uint64_t>(); s.events_left = record.take<uint64_t>(); s.stopped = record.take<uint32_t>(); s.lost_to_load = record.take<uint64_t>(); s.worlds_unread = record.take<uint64_t>(); }
        r.whole &= record.ok && record.at == record.end;
    }
    return r;
}

extern "C" uint8_t game_proclaim[];
Verdict judge(const Session &session, bool events_go) {
    Verdict v;
    std::vector<Row> rows(ROWS), forts(FORTS);
    std::map<uint32_t, uint64_t> strikes, renames, decrees;
    std::map<uint32_t, bool> misses_strikes, misses_decrees;
    uint64_t number = session.first_number;
    std::map<uint32_t, uint64_t> after_strike, after_decree;
    // Each gap ends at the next retained event. Claims arrive in deadline order.
    // Spend the earliest available numbers after this writer was last seen.
    std::map<uint64_t, uint64_t> gaps;
    auto lost_calls = [&](uint64_t after, uint64_t calls) {
        auto room = gaps.upper_bound(after);
        while (calls && room != gaps.end()) {
            uint64_t taken = calls < room->second ? calls : room->second;
            calls -= taken;
            room->second -= taken;
            if (!room->second) room = gaps.erase(room);
        }
        v.holes += calls != 0;
    };
    const Frame *last = nullptr;
    for (auto &f : session.frames) {
        if (f.loaded) v.loaded++; else v.frames++;
        v.lost += f.lost_before;
        v.carried += f.carried;
        v.pictures += f.other_picture;
        v.held += !f.placement;
        v.late += f.late;
        if (last && f.world == last->world && (f.hour <= last->hour || (uint64_t)(f.hour - last->hour - 1) != f.lost_before)) v.broken_hours++;
        last = &f;
        bool goes_on_further_up = events_go && f.lost_before;
        for (auto &r : f.changed) if (r.row < ROWS) rows[r.row] = r; else v.torn++;
        for (auto &r : f.forts) if (r.row < FORTS) forts[r.row] = r; else v.torn++;
        auto hour = truth.hours.find(f.hour);
        if (hour == truth.hours.end()) { v.broken_hours++; continue; }
        for (uint32_t i = 0; i < ROWS; i++) {
            v.torn += !f.halfway && rows[i].stock != -rows[i].mirror;
            v.stale += rows[i].stock < hour->second.least[i];
            v.broken_hours += !hour->second.most.empty() && rows[i].stock > hour->second.most[i];
            if (f.late || f.loaded || hour->second.newest.empty() || rows[i].stock <= hour->second.newest[i]) continue;
            if (!v.newer++) printf("INFO hour %d, row %u: recorded %lld, at its end %lld, before the next update %lld of %lld\n", f.hour, i, rows[i].stock, hour->second.least[i], hour->second.newest[i], hour->second.most[i]);
        }
        for (uint32_t i = 0; i < FORTS; i++) {
            v.torn += !f.halfway && forts[i].stock != -forts[i].mirror;
            bool known = forts[i].stock == hour->second.forts[i], is_newer = false;
            for (auto &[row, level, is_late] : hour->second.later) if (row == i && level == forts[i].stock) (is_late && !f.late && !f.loaded ? is_newer : known) = true;
            v.newer += is_newer && !known;
            v.stale += !known && !is_newer;
        }
        if (goes_on_further_up) {
            for (auto &[striker, serial] : strikes) misses_strikes[striker] = true;
            for (auto &[striker, number] : decrees) misses_decrees[striker] = true;
        }
        for (auto &e : f.events) {
            v.events++;
            v.numbers += goes_on_further_up ? e.number < number : e.number != number;
            v.skipped += goes_on_further_up && e.number > number;
            if (goes_on_further_up && e.number > number) gaps.emplace(e.number, e.number - number);
            number = e.number + 1;
            if (e.hook == DECREE) {
                uint32_t striker = (uint32_t)e.fields[0];
                uint64_t number = e.fields[1];
                auto known = decrees.find(striker);
                v.holes += known != decrees.end() && (misses_decrees[striker] ? number <= known->second : number != known->second + 1);
                if (known != decrees.end() && number > known->second + 1) lost_calls(after_decree[striker], number - known->second - 1);
                after_decree[striker] = e.number;
                decrees[striker] = number;
                misses_decrees[striker] = false;
                uint64_t there = number % 5 == 0 || number % 7 == 0 ? 0 : number % 11 == 0 ? 1 : 15;
                uint32_t struck = (uint32_t)e.fields[4];
                v.holes += e.fields[5] != there || (int64_t)e.fields[2] != -(int64_t)(number % 1000) || (there == 1 && e.fields[3] != NOWHERE);
                if (there == 15 && misses_strikes[striker]) {
                    if (struck > strikes[striker]) { lost_calls(after_strike[striker], struck - strikes[striker]); strikes[striker] = struck; }
                    after_strike[striker] = e.number;
                    misses_strikes[striker] = false;
                }
                if (there == 15) v.holes += (uint16_t)(e.fields[4] >> 32) != (uint16_t)number || (uint8_t)(e.fields[4] >> 48) != (uint8_t)(number >> 3) || (strikes.count(striker) && strikes[striker] != struck);
                continue;
            }
            // The reader takes the kept text out of the event once it has looked at it.
            if (e.hook == RENAME) { v.holes += e.fields[2] != 0 || e.fields[3] != 0; continue; }
            if (e.hook == PROCLAIM) { v.holes += e.fields[1] != 7 || e.fields[2] != (uint64_t)game_proclaim + 5; continue; }
            if (e.hook != STRIKE) continue;
            uint32_t striker = (uint32_t)e.fields[0];
            uint64_t serial = e.fields[1];
            auto known = strikes.find(striker);
            v.holes += known != strikes.end() && (misses_strikes[striker] ? serial <= known->second : serial != known->second + 1);
            if (known != strikes.end() && serial > known->second + 1) lost_calls(after_strike[striker], serial - known->second - 1);
            after_strike[striker] = e.number;
            strikes[striker] = serial;
            misses_strikes[striker] = false;
            double damage, result;
            float accuracy;
            uint32_t bits = (uint32_t)(e.fields[3] >> 32);
            memcpy(&damage, &e.fields[2], 8); memcpy(&result, &e.fields[5], 8); memcpy(&accuracy, &bits, 4);
            v.holes += damage != (double)serial / 7 || accuracy != 0.75f || (int32_t)e.fields[3] != -(int32_t)(serial % 1000) || e.fields[4] != 0xffffffff00000006
                || result != damage * 0.75f - (double)(serial % 1000) + (double)(5 + 0xffffffff00000006) + (double)serial + striker;
        }
        // A whole frame gives a lower bound even for writers that have stayed silent.
        // Charge that prefix now so it cannot be spent again when the next call arrives.
        if (!f.halfway) {
            auto require = [&](auto &seen, auto &missing, auto &after, const auto &made) {
                for (auto &[striker, serial] : seen) {
                    if (serial >= made[striker]) continue;
                    if (!missing[striker]) { v.holes++; continue; }
                    lost_calls(after[striker], made[striker] - serial);
                    serial = made[striker];
                }
            };
            require(strikes, misses_strikes, after_strike, hour->second.strikes);
            require(decrees, misses_decrees, after_decree, hour->second.decrees);
        }
        if (!f.late && !f.loaded && !hour->second.last_strikes.empty()) {
            for (auto &[striker, serial] : strikes) v.newer += serial > hour->second.last_strikes[striker];
            for (auto &[striker, number] : decrees) v.newer += number > hour->second.last_decrees[striker];
        }
        for (auto &[row, name] : f.names) {
            v.names++;
            uint32_t striker; unsigned long long serial;
            if (row >= ROWS || sscanf(name.c_str(), "%u/%llu ", &striker, &serial) != 2) { v.holes++; continue; }
            auto known = renames.find(striker);
            v.holes += known != renames.end() && serial != known->second + 1;
            renames[striker] = serial;
        }
    }
    return v;
}
void check_session(const Session &s, const Verdict &v, uint32_t stopped) {
    check(v.torn == 0, "no value is torn in %zu frames of %u rows", v.frames, ROWS);
    check(v.stale == 0 && v.carried > 0, "no value is older than its hour, though %zu frames carried unmarked rows", v.carried);
    check(v.newer == 0, "no value is newer than its hour, but for %zu hours that say so themselves", v.late);
    check(v.holes == 0 && v.events > 0, "no call is missing among %zu events and %zu names, by each thread's own serial numbers", v.events, v.names);
    check(v.numbers == 0 && s.ended && s.next_number >= s.first_number + v.events, "event numbers go up by one from %llu to %llu, none twice", s.first_number, s.next_number);
    check(v.broken_hours == 0 && s.ended && s.hours == v.frames + s.lost && v.lost <= s.lost, "each of %llu hours is a frame (%zu) or counted as lost (%llu)", s.hours, v.frames, s.lost);
    check(v.pictures == 0, "the kept picture of the game holds what the game holds, and each kept text is the one that its event names, in each frame");
    if (stopped) check(s.stopped == stopped, "the recording itself says that it was cut short");
    else {
        check(s.stopped == 0 && s.lost * 2 <= s.hours + 6, "nothing cut it short, and most hours are recorded: %llu of %llu are lost", s.lost, s.hours);
        if (s.lost * 20 > s.hours + 60) printf("NOTE more than one hour in twenty was lost, by count: %llu of %llu\n", s.lost, s.hours);
    }
}
