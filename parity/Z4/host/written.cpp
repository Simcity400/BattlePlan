#include "scenarios.h"
#include <filesystem>

static std::string book;
static void note_all() {
    for (auto &[hour, h] : truth.hours) {
        book += std::to_string(game_world.load_signal) + " " + std::to_string(game_world.campaign) + " " + std::to_string(hour);
        for (uint32_t i = 0; i < ROWS; i++) book += " " + std::to_string(h.least[i]) + "," + std::to_string(h.most.empty() ? (int64_t)game_world.countries[i].stock : h.most[i]);
        for (uint32_t i = 0; i < FORTS; i++) {
            book += " " + std::to_string(h.forts[i]);
            for (auto &done : h.later) if (done.row == i) book += "/" + std::to_string(done.level);
        }
        book += "\n";
    }
    write_file(folder + L"\\truth.txt", book.data(), book.size());
    truth.hours.clear();
    note_hour();
}

static bool finalize(const Recorder &r, const wchar_t *name, DWORD wanted = 0) {
    // Today's app takes a session away once it has finished it.
    std::error_code wrong;
    std::filesystem::create_directories(folder + L"\\kept", wrong);
    std::filesystem::copy(r.session, folder + L"\\kept\\" + std::filesystem::path(r.session).filename().wstring(), std::filesystem::copy_options::recursive, wrong);
    if (wrong) { check(false, "the test keeps a copy of %ls: %s", r.session.c_str(), wrong.message().c_str()); return false; }
    static wchar_t program[MAX_PATH * 4];
    DWORD length = GetEnvironmentVariableW(L"RUST_CLI", program, ARRAYSIZE(program));
    if (!length || length >= ARRAYSIZE(program)) {
        check(false, "today's app must finish our session: RUST_CLI is missing or too long");
        return false;
    }
    std::wstring line = L"\"" + std::wstring(program) + L"\" dev finalize \"" + r.session + L"\" --out \"" + r.replay + L"\"";
    SECURITY_ATTRIBUTES inherited{sizeof inherited, nullptr, TRUE};
    STARTUPINFOW start{};
    start.cb = sizeof start;
    start.dwFlags = STARTF_USESTDHANDLES;
    start.hStdOutput = start.hStdError = CreateFileW((folder + L"\\" + name).c_str(), GENERIC_WRITE, FILE_SHARE_READ, &inherited, CREATE_ALWAYS, 0, nullptr);
    PROCESS_INFORMATION child{};
    bool started = CreateProcessW(nullptr, line.data(), nullptr, nullptr, TRUE, CREATE_NO_WINDOW, nullptr, nullptr, &start, &child);
    DWORD code = 99;
    if (started) {
        if (WaitForSingleObject(child.hProcess, 180000) != WAIT_OBJECT_0) TerminateProcess(child.hProcess, 98);
        WaitForSingleObject(child.hProcess, INFINITE);
        GetExitCodeProcess(child.hProcess, &code);
        CloseHandle(child.hThread);
        CloseHandle(child.hProcess);
    }
    CloseHandle(start.hStdOutput);
    check(code == wanted, "today's app finishes what we wrote%s: %ls (%lu)", wanted ? ", and says that it isn't whole" : "", name, code);
    return code == wanted;
}

static void place(Recorder &r, const wchar_t *name) { r.session = folder + L"\\" + name; r.bin = r.session + L"\\bin"; }
static const char *const CAMPAIGNS[] = {"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6", "7a0c5f52-94c5-4a53-9a52-3a1b54fd9c10"};
static void play_settled(const Recorder &r, int hours) { for (int i = 0; i < hours; i++) { play_hour(); r.settle(); } }

static void check_last_status(const Recorder &r, uint32_t campaign) {
    std::string status = r.status();
    check(has(status, "\"state\":\"detached\"") && has(status, "\"drain_complete\":true") && has(status, "\"error\":null"), "the last status says that all is over and nothing is wrong");
    check(has(status, ("\"campaign\":\"" + std::string(CAMPAIGNS[campaign]) + "\"").c_str()) && has(status, ("\"last_hour\":" + std::to_string(game_world.hour) + ",").c_str()) && has(status, "\"spool_work\":{\"columnar\":[],\"columnar_finished\":[{") && has(status, "\"last_error\":null"),
        "it still says what was written, though the writer is gone: hour %d", game_world.hour);
}

static void load_another(uint32_t campaign, int32_t hour, uint64_t save) {
    note_all();
    truth.hours.clear();
    game_world.hour = hour;
    game_world.campaign = campaign;
    game_world.load_signal = game_world.load_signal + 1;
    game_world_load(&game_world, save);
    note_hour();
}

static bool answered(const Recorder &r, const char *token, const std::string &wish, const char *answer) {
    std::wstring name(token, token + strlen(token)), to = r.session + L"\\history-requests";
    std::string text = std::string(token) + " " + wish;
    CreateDirectoryW(to.c_str(), nullptr);
    write_file(to + L"\\" + name + L".tmp", text.data(), text.size());
    if (!MoveFileExW((to + L"\\" + name + L".tmp").c_str(), (to + L"\\" + name + L".request").c_str(), MOVEFILE_REPLACE_EXISTING)) return false;
    std::string wanted = std::string(token) + " " + answer;
    return wait_until([&] { return r.file((L"history-completed\\" + name + L".ack").c_str()) == wanted || r.file((L"history-requests\\" + name + L".ack").c_str()) == wanted; }, 20000);
}

static bool given_back(const Recorder &r, const char *token) {
    std::wstring name(token, token + strlen(token));
    write_file(r.session + L"\\history-requests\\" + name + L".return", "", 0);
    std::string wanted = std::string(token) + " ok";
    return wait_until([&] { return r.file((L"history-completed\\" + name + L".returned").c_str()) == wanted; }, 20000);
}

static void written() {
    game_world.hour = 100;
    for (int i = 0; i < 3; i++) play_hour();
    Recorder one(dll, folder);
    check(one.attach() && one.reads(), "ready");
    play_settled(one, 15);
    for (int i = 0; i < 25; i++) play_hour();
    one.settle();
    one.settle_status();
    check(has(one.status(), "\"state\":\"recording\""), "it records");
    one.close();
    play_settled(one, 10);
    check(one.come_back(), "the recorder's program was killed: ten hours later the next one finds the events of the first");
    check(one.leave(), "and calls the recording off");
    check_left(one, nullptr);
    check_last_status(one, 0);
    note_all();
    if (!finalize(one, L"finalize-1.txt")) return;

    Recorder two(dll, folder, true);
    place(two, L"session-2");
    check(two.attach() && two.reads(), "a second recording of the same game, which stands still");
    // The game is let go before the writer has said anything about the hour that he has already.
    play_hour();
    play_settled(two, 9);
    two.settle_status();
    two.settle_status();
    check(has(two.status(), "\"dropped_frames\":0"), "the last recorded hour was read once more, and the hour behind it is no loss");
    load_another(0, game_world.hour - 20, 3);
    play_settled(two, 12);
    load_another(1, 500, 5);
    play_settled(two, 8);
    uint64_t since = GetTickCount64();
    bool closed = answered(two, "00001-7", std::string("close ") + CAMPAIGNS[0] + " 2", "ok");
    uint64_t took = GetTickCount64() - since;
    check(closed && took < 2000, "the campaign that was left is closed in a paused game: %llu ms", took);
    check(answered(two, "00002-7", std::string("release ") + CAMPAIGNS[1], "refused the campaign is recording"), "the one that is played isn't let go of");
    check(answered(two, "00003-7", std::string("release ") + CAMPAIGNS[0], "ok") && given_back(two, "00003-7"), "the other is, and is held again");
    play_settled(two, 4);
    check(two.leave(), "called off, done and gone");
    check_left(two, nullptr);
    check_last_status(two, 1);
    note_all();
    if (!finalize(two, L"finalize-2.txt")) return;

    Recorder three(dll, folder, true);
    place(three, L"session-3");
    check(three.attach() && three.reads(), "a third one");
    play_settled(three, 9);
    three.settle_status();
    note_all();
    check_game();
    printf("END of written, the game is killed\n");
    TerminateProcess(GetCurrentProcess(), failures ? 1 : 9);
}

static void late() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 3);
    std::string held;
    for (int i = 0; i < 3; i++) { held += std::to_string(hold_an_hour_up(r)) + "\n"; play_settled(r, 2); }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_last_status(r, 0);
    note_all();
    write_file(folder + L"\\held.txt", held.data(), held.size());
    check_game();
}

// A disk that takes nothing for a while, as far as the recording goes.
static std::atomic<bool> is_full{false};
static std::atomic<uint32_t> times_refused{0}, refusals_left{0};
static BOOL(WINAPI *plain_write)(HANDLE, LPCVOID, DWORD, LPDWORD, LPOVERLAPPED);
static BOOL WINAPI write_unless_full(HANDLE file, LPCVOID bytes, DWORD length, LPDWORD written, LPOVERLAPPED at) {
    wchar_t name[1024];
    DWORD letters = is_full || refusals_left ? GetFinalPathNameByHandleW(file, name, ARRAYSIZE(name), 0) : 0;
    std::wstring_view path(name, letters < ARRAYSIZE(name) ? letters : 0);
    if (!path.ends_with(L".h4s") && !path.ends_with(L".h4j") && !path.ends_with(L"disk.try")) return plain_write(file, bytes, length, written, at);
    times_refused++;
    if (refusals_left) refusals_left--;
    if (written) *written = 0;
    SetLastError(ERROR_DISK_FULL);
    return FALSE;
}
static uint64_t in_status(const std::string &status, const char *field) {
    size_t at = status.find(std::string("\"") + field + "\":");
    return at == std::string::npos ? ~0ull : strtoull(status.c_str() + at + strlen(field) + 3, nullptr, 10);
}
static uint64_t hours_written(const Recorder &r) { uint64_t hours = in_status(r.status(), "hours"); return hours == ~0ull ? 0 : hours; }
struct Played { uint64_t load; int32_t hour; };
static Played this_hour(int later = 0) { return {(uint64_t)game_world.load_signal, game_world.hour + later}; }
static void put_list(const wchar_t *name, const std::vector<Played> &hours) {
    std::string text;
    for (auto &[load, hour] : hours) text += std::to_string(load) + " " + std::to_string(hour) + "\n";
    write_file(folder + L"\\" + name, text.data(), text.size());
}
static void disk() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    check(wait_until([&] { return hours_written(r) == 5; }, 20000), "five hours are recorded");
    replace_import(r.module, "WriteFile", write_unless_full, plain_write);
    r.rehearse(AT_WRITE, WAIT, 1);
    std::vector<Played> lost{this_hour(1)};
    play_settled(r, 8);
    check(wait_until([&] { return r.reached(AT_WRITE) != 0; }), "eight hours wait for the writer");
    refusals_left = 1;
    r.rehearse(AT_WRITE, NOTHING, 0);
    bool all = wait_until([&] { return hours_written(r) == 12; }, 20000);
    check(all && !refusals_left, "one refusal costs one hour, and the seven behind it, which were read before anybody knew, are there: %llu of 12", hours_written(r));
    // So long that a recording that asks for whole hours less and less often would miss a day.
    is_full = true;
    size_t tried = 0;
    for (int i = 0; i < 40; i++) { uint32_t before = times_refused; play_settled(r, 1); lost.push_back(this_hour()); tried += wait_until([&] { return times_refused > before; }, 20000); }
    check(tried == 40, "the disk is asked at each of 40 hours that it refuses: %zu", tried);
    is_full = false;
    play_settled(r, 4);
    all = wait_until([&] { return hours_written(r) == 16; }, 20000);
    check(all, "the first hour that it takes again is there, and all behind it: %llu of 16", hours_written(r));
    is_full = true;
    for (int i = 0; i < 3; i++) { play_settled(r, 1); lost.push_back(this_hour()); }
    load_another(0, game_world.hour - 2, 3);
    // The world itself is told as well, before its first update. The core counts no hour for it.
    lost.push_back(this_hour());
    for (int i = 0; i < 2; i++) { uint32_t before = times_refused; play_settled(r, 1); lost.push_back(this_hour()); wait_until([&] { return times_refused > before; }, 20000); }
    // The writer comes behind the reader: what he hasn't tried yet the disk would take.
    bool refused = wait_until([&] { return in_status(r.status(), "dropped_frames") == lost.size() - 1; }, 20000);
    check(refused, "every hour until then is refused before the disk takes one again: %llu of %zu", in_status(r.status(), "dropped_frames"), lost.size() - 1);
    is_full = false;
    play_settled(r, 4);
    all = wait_until([&] { return hours_written(r) == 20; }, 20000);
    check(all, "a save that is loaded while the disk refuses costs no hour that it takes: %llu of 20", hours_written(r));
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), ("\"dropped_frames\":" + std::to_string(lost.size() - 1)).c_str()), "the last status counts %zu lost hours", lost.size() - 1);
    note_all();
    put_list(L"lost.txt", lost);
    finalize(r, L"finalize-1.txt");
    check_game();
}

// Hours that nobody can read: right behind a load, and at the end. The first ones of a world are asked for again until the next update begins, so the last of them is there, and late.
static void unread_hours() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    std::vector<Played> lost, late;
    for (int unread : {3, 1, 0}) {
        r.rehearse(AT_FRAME, ALWAYS, 0);
        if (!unread) {
            for (int i = 0; i < 3; i++) { play_settled(r, 1); lost.push_back(this_hour()); }
            break;
        }
        load_another(0, game_world.hour - 2, 3);
        for (int i = 1; i < unread; i++) { play_settled(r, 1); lost.push_back(this_hour()); }
        play_settled(r, 1);
        late.push_back(this_hour());
        r.rehearse(AT_FRAME, NOTHING, 0);
        play_settled(r, 4);
    }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), ("\"dropped_frames\":" + std::to_string(lost.size()) + ",").c_str()), "the last status counts %zu lost hours, and not those that were read at the second try", lost.size());
    note_all();
    put_list(L"lost.txt", lost);
    put_list(L"late.txt", late);
    check_game();
}

// The reader stands still while hours end, in the middle of a campaign and behind a load: they are missing by their clocks, and nobody has loaded anything meanwhile. The last of them is read once the reader is back.
static void gone_on_without() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    std::vector<Played> lost, late;
    for (bool loads : {false, true, false}) {
        r.rehearse(AT_READ, WAIT, 1);
        if (loads) load_another(0, game_world.hour - 2, 3);
        for (int i = 0; i < 6; i++) { play_hour(); lost.push_back(this_hour()); }
        check(r.reached(AT_READ) != 0, "the reader stands still, and the game has gone on for six hours");
        late.push_back(lost.back());
        lost.pop_back();
        r.rehearse(AT_READ, NOTHING, 0);
        check(wait_until([&] { return !r.look().unread; }, 10000), "the reader is back");
        Sleep(50);
        play_settled(r, 5);
    }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), ("\"dropped_frames\":" + std::to_string(lost.size()) + ",").c_str()) && has(r.status(), "\"readings_cut_short\":3"), "the last status counts %zu lost hours in three readings that were cut short", lost.size());
    note_all();
    put_list(L"lost.txt", lost);
    put_list(L"late.txt", late);
    finalize(r, L"finalize-1.txt");
    check_game();
}

// With the real reader: one hour of a campaign is given up behind its clock. The hour behind it is whole.
static void one_unread(bool pressure = false) {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    const auto point = pressure ? AT_FRAME : AT_NOBODY;
    r.rehearse(point, TRAP, 1);
    play_settled(r, 1);
    std::vector<Played> lost{this_hour()};
    check(r.reached(point) != 0, "the hour was given up behind its clock");
    play_settled(r, pressure ? 682 : 6);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), "\"dropped_frames\":1,"), "the last status counts one lost hour");
    note_all();
    put_list(L"lost.txt", lost);
    if (pressure) {
        check(has(r.status(), "\"hours\":687,"), "all 682 hours behind the allocation refusal were counted");
        Recorder next(dll, folder, true);
        place(next, L"session-2");
        check(next.attach() && next.reads(), "the same game can be recorded again");
        play_settled(next, 2);
        check(next.leave(), "the second collector leaves");
        check_left(next, nullptr);
        check(has(next.status(), "\"hours\":2,") && has(next.status(), "\"dropped_frames\":0,"), "both following hours were recorded");
    }
    check_game();
}

// With the real reader: the game goes on without it in each job of a reading. Each such hour is read once more before the next update, and says that it is late.
static void cut_in_each_job() {
    enum { JOBS = 14 };
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    std::vector<Played> late;
    size_t reached = 0;
    for (int job = 1; job <= JOBS && !r.has_stopped(); job++) {
        r.rehearse(AT_PART, CUT, job);
        play_settled(r, 1);
        Sleep(20); // until the reader is back nobody hears an update begin
        late.push_back(this_hour());
        reached += r.reached(AT_PART) != 0;
        play_settled(r, 2);
    }
    check(!r.has_stopped() && reached == JOBS, "%zu readings were cut in one job each, and the recording goes on: %s", reached, r.file(L"bin\\collector.error.txt").c_str());
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    std::string status = r.status();
    check(has(status, "\"dropped_frames\":0,") && has(status, "\"readings_cut_short\":14") && has(status, "\"worker_panic\":null") && in_status(status, "hours") == 5 + JOBS * 3, "no hour is lost and nothing trapped: %llu hours", in_status(status, "hours"));
    note_all();
    put_list(L"lost.txt", {});
    put_list(L"late.txt", late);
    check_game();
}
// With the real reader: one of its jobs traps, three times in a run. Each time that hour is missing, and the next one is read whole by a new reader.
static void trap_in_jobs(Place place, std::initializer_list<int> jobs) {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    std::vector<Played> lost;
    for (int job : jobs) {
        r.rehearse(place, TRAP, job);
        play_settled(r, 1);
        lost.push_back(this_hour());
        check(r.reached(place) != 0 && !r.has_stopped(), "job %d traps, and the recording goes on: %s", job, r.file(L"bin\\collector.error.txt").c_str());
        play_settled(r, 4);
    }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    std::string status = r.status();
    check(has(status, ("\"dropped_frames\":" + std::to_string(lost.size()) + ",").c_str()) && has(status, ("\"readings_broken\":" + std::to_string(lost.size())).c_str()) && in_status(status, "hours") == 5 + 4 * lost.size(), "just those %zu hours are lost, of %llu", lost.size(), in_status(status, "hours"));
    note_all();
    put_list(L"lost.txt", lost);
    check_game();
}

// With the real reader: a job that a job of the reading has dealt out itself traps, three times in a run, each time in an hour that is read whole because the one before it was given up.
static void trap_when_whole(Place at) {
    enum { TIMES = 3 };
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    std::vector<Played> lost;
    for (int i = 0; i < TIMES; i++) {
        for (Place one : {AT_NOBODY, at}) {
            r.rehearse(one, TRAP, 1);
            play_settled(r, 1);
            lost.push_back(this_hour());
            check(r.reached(one) != 0 && !r.has_stopped(), "it is lost, and the recording goes on: %s", r.file(L"bin\\collector.error.txt").c_str());
        }
        play_settled(r, 3);
    }
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    std::string status = r.status();
    check(in_status(status, "dropped_frames") == 2 * TIMES && in_status(status, "readings_broken") == TIMES && in_status(status, "hours") == 5 + 3 * TIMES, "just those hours are lost: %llu, and %llu are there", in_status(status, "dropped_frames"), in_status(status, "hours"));
    note_all();
    put_list(L"lost.txt", lost);
    check_game();
}
// With the real reader: a job that a job of the reading has dealt out itself traps at every hour from here on. The third ends the recording by name, and the same game is recorded again.
static void trap_in_each_hour(Place at) {
    enum { MOST = 3 };
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    r.rehearse(AT_NOBODY, TRAP, 1); // so that the hour behind it is read whole
    play_settled(r, 1);
    r.rehearse(at, ALWAYS, 0);
    int hours = 0;
    while (hours < 3 * MOST && !r.has_stopped()) { play_hour(); hours++; wait_until([&] { return r.has_stopped() || !r.look().unread; }, 10000); }
    check(hours == MOST, "a trap in each hour stops the recording at the third: %d", hours);
    if (!r.has_stopped()) { r.leave(); return; }
    check(r.wait_done() && r.wait_gone(), "the collector takes itself out, without being called off");
    check_left(r, "reading an hour: ");
    std::string status = r.status();
    check(has(status, "\"readings_broken\":3") && has(status, "\"dropped_frames\":4,"), "the status counts the four hours: %llu", in_status(status, "dropped_frames"));
    Recorder next(dll, folder, true);
    place(next, L"session-2");
    check(next.attach() && next.reads(), "the same game can be recorded again");
    play_settled(next, 3);
    check(next.leave(), "the second collector leaves");
    check_left(next, nullptr);
    check(has(next.status(), "\"hours\":3,") && has(next.status(), "\"dropped_frames\":0,"), "and all hours behind it were recorded");
    check_game();
}
// With the real reader: every job that a job of the reading deals out itself traps once, in an hour that is read whole. Each time that hour is lost and no other, and the next one is there.
static void trap_in_each_errand() {
    enum { AT_ONCE = 3, MOST = 400, LEAST = 20 };
    game_world.hour = 100;
    play_hour();
    std::string doors;
    size_t trapped = 0, wrong = 0;
    bool is_over = false;
    for (int job = 1; !is_over && job < MOST;) {
        Recorder r(dll, folder + L"\\" + std::to_wstring(job));
        if (!r.attach() || !r.reads()) { check(false, "ready, job %d", job); return; }
        play_settled(r, 1);
        size_t here = 0, unread = 0;
        for (int i = 0; i < AT_ONCE && !is_over; i++, job++) {
            r.rehearse(AT_NOBODY, TRAP, 1);
            play_settled(r, 1);
            unread++;
            r.rehearse(AT_INNER, TRAP, job);
            play_settled(r, 1);
            is_over = !r.reached(AT_INNER);
            r.rehearse(AT_INNER, NOTHING, 0);
            here += !is_over;
            play_settled(r, 2);
        }
        std::string steps = r.file(L"progress");
        bool goes_on = !r.has_stopped();
        bool right = r.leave() && goes_on && in_status(r.status(), "readings_broken") == here && in_status(r.status(), "dropped_frames") == here + unread;
        if (!right) { wrong++; printf("INFO up to job %d: %llu broken, %llu lost, not %zu and %zu\n", job, in_status(r.status(), "readings_broken"), in_status(r.status(), "dropped_frames"), here, here + unread); }
        trapped += here;
        for (size_t at = 0; (at = steps.find("drilled ", at)) != std::string::npos; at++) {
            std::string name = steps.substr(at + 8, steps.find_first_of(" \r\n", at + 8) - at - 8);
            if (!has(doors, (" " + name + ",").c_str())) doors += " " + name + ",";
        }
    }
    check(trapped >= LEAST && is_over, "each job that a job deals out has trapped once, %zu of them, behind these doors:%s", trapped, doors.c_str());
    check(wrong == 0, "each trap costs its hour and no other, and the recording goes on: %zu recordings are wrong", wrong);
    check_game();
}

// With the real reader: another campaign is loaded of which nothing but the clock can be read, and then the first one again. The lost hours are the other one's.
static void world_unread() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    r.rehearse(AT_QUEUE, ALWAYS, 2);
    load_another(1, 500, 5);
    std::vector<Played> lost;
    for (int i = 0; i < 4; i++) { play_settled(r, 1); lost.push_back(this_hour()); }
    load_another(0, 90, 3);
    play_settled(r, 6);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), "\"dropped_frames\":4,"), "the last status counts four lost hours");
    note_all();
    put_list(L"lost.txt", lost);
    check_game();
}

// Refuse a real request and its retry, then let the same game go on with memory again.
static void one_allocation() {
    extern void refuse_one_allocation(HMODULE, DWORD);
    extern int64_t refused_requests();
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    r.settle_status();
    r.rehearse(AT_LOCKED_READ, WAIT, 1);
    // The next game call inside play_hour may need the reader to finish.
    // Release it from here before the watchdog has to let the game go on.
    bool ready = false;
    std::thread control([&] {
        ready = wait_until([&] { return r.reached(AT_LOCKED_READ) != 0; }) && is_hooked();
        if (ready) refuse_one_allocation(r.module, r.reached(AT_LOCKED_READ));
        r.rehearse(AT_LOCKED_READ, NOTHING, 0);
    });
    play_hour();
    control.join();
    check(ready, "the reader waits at hour 107");
    check(wait_until([&] { return refused_requests() == 2; }), "the request and retry both failed");
    check(wait_until([&] { return r.has_stopped() || !r.look().unread; }), "the reader answered");
    std::vector<Played> lost{this_hour()};
    for (int i = 0; i < 682 && !r.has_stopped(); i++) {
        play_hour();
        if (!wait_until([&] { return r.has_stopped() || !r.look().unread; })) break;
    }
    check(!r.has_stopped() && game_world.hour == 789, "recording went on for all 682 hours");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check(has(r.status(), "\"dropped_frames\":1,"), "the last status counts one lost hour");
    check(has(r.file(L"progress"), " reading_refused_bytes at 107: "), "the refused allocation names the missing hour in progress");
    check(r.file(L"collector-failure-detail.json").empty(), "a transient refusal is not a terminal failure");
    note_all();
    put_list(L"lost.txt", lost);
    check_game();
}

// With the real reader and the real writer: in one hour five tables are told as of an hour that the recording hasn't got. Each is refused by name in that hour, and no hour is lost. The writer names a table once, so whether the next hour has it whole is asked of the recording (whole_game.py, R16).
static void some_refused() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 5);
    r.rehearse(AT_SAID, TRAP, 1);
    play_settled(r, 1);
    std::string at = "spool validation refused at hour " + std::to_string(game_world.hour) + ": ";
    check(r.reached(AT_SAID) != 0, "the hour was told wrongly");
    play_settled(r, 6);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    std::string told = r.file(L"progress");
    size_t all = 0, own = 0;
    for (size_t from = 0; (from = told.find("spool validation refused at hour ", from)) != std::string::npos; from++) { all++; own += told.compare(from, at.size(), at) == 0; }
    bool named = true;
    for (const char *table : {"RelationOpinions", "RelationTuples", "ResearchTechnologies", "CountryStabilityInputs", "CountryStabilityLines"}) named &= has(told, (at + table + ": told since hour " + std::to_string(game_world.hour - 6)).c_str());
    check(named && all == 5 && own == 5, "the five tables are refused by name in that hour, and no other table was before: %zu of %zu", own, all);
    check(has(r.status(), "\"dropped_frames\":0,"), "no hour is lost with it");
    note_all();
    put_list(L"lost.txt", {});
    check_game();
}

// A second recording of a paused game: the disk refuses its first hour, and nobody can read the last two.
static void again() {
    game_world.hour = 100;
    play_hour();
    Recorder one(dll, folder);
    check(one.attach() && one.reads(), "ready");
    play_settled(one, 5);
    check(one.leave(), "called off, done and gone");
    check_left(one, nullptr);
    note_all();
    if (!finalize(one, L"finalize-1.txt")) return;
    Recorder two(dll, folder, true);
    place(two, L"session-2");
    check(two.attach() && two.reads(), "a second recording of the same game, which stands still");
    replace_import(two.module, "WriteFile", write_unless_full, plain_write);
    is_full = true;
    uint32_t before = times_refused;
    play_settled(two, 1);
    std::vector<Played> lost{this_hour()};
    check(wait_until([&] { return times_refused > before; }, 20000), "the disk refuses its first hour");
    is_full = false;
    play_settled(two, 3);
    bool all = wait_until([&] { return hours_written(two) == 3; }, 20000);
    check(all, "the three behind it are there: %llu of 3", hours_written(two));
    two.rehearse(AT_FRAME, ALWAYS, 0);
    for (int i = 0; i < 2; i++) { play_settled(two, 1); lost.push_back(this_hour()); }
    check(two.leave(), "called off, done and gone");
    check_left(two, nullptr);
    check(has(two.status(), "\"dropped_frames\":3,"), "the last status counts three lost hours");
    note_all();
    put_list(L"lost.txt", lost);
    finalize(two, L"finalize-2.txt");
    check_game();
}

static void snapshot(const Recorder &r, const wchar_t *name) {
    r.settle_status();
    auto status = r.status();
    write_file(folder + L"\\" + name, status.data(), status.size());
}

/// A read in the middle of a change. With two in a row the writer learns that the first was lost only after both repairs.
static void doubt(bool whole, bool twice) {
    if (whole) lay_world();
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 4);
    if (whole) r.settle_status();
    play_settled(r, 1);
    if (whole) snapshot(r, L"before.json");
    if (twice) {
        check(wait_until([&] { return hours_written(r) == 5; }, 20000), "five hours are recorded");
        replace_import(r.module, "WriteFile", write_unless_full, plain_write);
        r.rehearse(AT_WRITE, WAIT, 1);
    }
    Commands nothing{[] {}, 0};
    std::function<void()> update = [&] { game_hourly(&game_world, &nothing); note_hour(); };
    r.settle();
    update();
    stock_does = &update;
    set_stock(QUIET_ROW, 5000, 0);
    // The update in the middle of the writer waits until the hour before it has been read, and that one is read past the writer.
    std::string half = std::to_string(game_world.hour - 1) + "\n";
    if (twice) {
        stock_does = &update;
        set_stock(QUIET_ROW, 5000, 0);
        check(wait_until([&] { return r.reached(AT_WRITE) != 0; }), "the first half done hour waits to be written");
    }
    if (whole) {
        r.settle();
        r.settle_status();
        play_settled(r, 1);
        snapshot(r, L"after.json");
    }
    if (twice) {
        refusals_left = 1;
        r.rehearse(AT_WRITE, NOTHING, 0);
        check(wait_until([&] { return in_status(r.status(), "dropped_frames") == 1; }, 20000), "the disk refused just the first half done hour");
    }
    play_settled(r, 6);
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    note_all();
    write_file(folder + L"\\half.txt", half.data(), half.size());
    check_game();
}

static void commands_trap() {
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    play_settled(r, 3);
    r.rehearse(AT_LOCKED_HOOK, ALWAYS, 0);
    r.rehearse(AT_WRITE, WAIT, 1);
    play_settled(r, 1);
    check(wait_until([&] { return r.reached(AT_WRITE) != 0; }), "the writer is held up");
    play_settled(r, 6);
    std::string read = std::to_string(game_world.hour) + "\n";
    r.rehearse(AT_READ, ALWAYS, 0);
    for (int i = 0; i < 3; i++) { play_hour(); wait_until([&] { return r.has_stopped() || !r.look().unread; }); }
    check(wait_until([&] { return r.has_stopped(); }), "the reader traps in every hour, and what the players did can't be taken any more: the recording stops with seven hours unwritten");
    r.rehearse(AT_WRITE, NOTHING, 0);
    check(r.wait_done() && r.wait_gone(), "done and gone");
    check_left(r, "reading an hour: ");
    note_all();
    write_file(folder + L"\\read.txt", read.data(), read.size());
    check_game();
}

int open_files(const std::wstring &below) {
    int open = 0;
    for (auto &entry : std::filesystem::recursive_directory_iterator(below)) {
        if (!entry.is_regular_file()) continue;
        HANDLE alone = CreateFileW(entry.path().c_str(), GENERIC_READ, 0, nullptr, OPEN_EXISTING, 0, nullptr);
        if (alone == INVALID_HANDLE_VALUE) { open++; printf("INFO %ls is still open: %lu\n", entry.path().c_str(), GetLastError()); } else CloseHandle(alone);
    }
    return open;
}
static void poisoned(Place place_of_trap) {
    game_world.hour = 100;
    play_hour();
    Recorder one(dll, folder);
    check(one.attach() && one.reads(), "ready");
    play_settled(one, 5);
    check(wait_until([&] { return in_status(one.status(), "hours") == 5; }, 20000), "five hours are recorded");
    int32_t before = game_world.hour - 5;
    one.rehearse(place_of_trap, TRAP, 1);
    for (int i = 0; i < 400 && !one.has_stopped(); i++) { play_hour(); wait_until([&] { return !one.look().unread || one.has_stopped(); }, 30000); Sleep(20); }
    check(one.has_stopped(), "a trap ends a value that the writer needs, and with it the recording");
    for (int i = 0; i < 3; i++) play_hour();
    bool left = one.wait_done() && one.wait_gone();
    check(left, "the DLL finishes, and leaves the game");
    if (!left) printf("INFO %s\n", one.file(L"bin\\collector.resident.txt").c_str());
    std::string status = one.status();
    // The reader may find the poisoned queue before the writer reports the trap.
    // In either order the last status must identify the writer and the actual trap.
    const char *poison = "the hours that wait to be written: a trap has spoilt it";
    bool queue_first = place_of_trap == AT_QUEUE && has(status, poison);
    check_left(one, queue_first ? poison : "writing the recording: ");
    if (place_of_trap == AT_QUEUE) {
        check(has(status, "\"worker_panic\":\"writing the recording panicked: trap:"),
              "the status names the writer's trap even when the reader reported the queue first");
    }
    uint64_t hours = in_status(status, "hours"), lost = in_status(status, "dropped_frames"), played = (uint64_t)(game_world.hour - before);
    check(hours >= 5 && hours + lost <= played && hours + lost + 3 >= played, "of %llu hours %llu are recorded and %llu named as lost", played, hours, lost);
    check(open_files(one.session) + open_files(one.replay) == 0, "no file of the recording is open any more");
    check(one.file(L"history-requests\\detached") == "history leases released", "the recorder reads that every recording was let go of");
    note_all();
    std::string count = std::to_string(hours) + "\n";
    write_file(folder + L"\\count.txt", count.data(), count.size());
    // The hour at which the game stood when we came is a frame as well.
    bool finished = finalize(one, L"finalize-1.txt", 1);
    check(finished && has(one.file(L"..\\finalize-1.txt"), ("hours_saved=" + std::to_string(hours + 1) + "\n").c_str()), "and has every hour that we counted");
    if (!finished) return;
    Recorder two(dll, folder, true);
    place(two, L"session-2");
    check(two.attach() && two.reads(), "the same game is recorded again");
    play_settled(two, 10);
    check(two.leave(), "called off, done and gone");
    check_left(two, nullptr);
    check_last_status(two, 0);
    note_all();
    finalize(two, L"finalize-2.txt");
    check_game();
}

extern "C" void game_enter_passage(Seen *);
/* The lists that the game was started with are being read by a hook when the first capture comes: it breaks off there, or takes its time. */
static void roster(bool traps) {
    lay_world();
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    check(r.attach() && r.reads(), "ready");
    r.rehearse(AT_LOCKED_HOOK, traps ? TRAP : WAIT, 1);
    std::thread command([] { Seen seen{}; game_enter_passage(&seen); });
    check(wait_until([&] { return r.reached(AT_LOCKED_HOOK) != 0; }), "a hook is in the middle of the lists");
    if (traps) command.join();
    int hours = 0;
    for (; hours < 10 && !r.has_stopped(); hours++) { play_hour(); wait_until([&] { return r.has_stopped() || !r.look().unread; }, 3000); }
    bool goes_on = !r.has_stopped();
    /* The DLL can't leave while that hook stands in it. */
    if (!traps) { r.rehearse(AT_LOCKED_HOOK, NOTHING, 0); command.join(); }
    if (!goes_on) r.wait_done();
    check(goes_on, "the recording goes on, whoever was at them: %s", r.file(L"bin\\collector.error.txt").c_str());
    if (!goes_on) return;
    r.settle();
    check(has(r.file(L"progress"), " hook family commands_alike withdrawn: ") == traps, "the family of that hook %s", traps ? "is gone by name" : "still stands");
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_last_status(r, 0);
    check(in_status(r.status(), "hours") >= 10, "its hours are recorded: %llu", in_status(r.status(), "hours"));
}

/* The game doesn't run with what the recorder expects, or nobody can read what it runs with: every hour is recorded all the same, and the session says how sure its content is. */
static void content(const char *expected, bool is_there, const char *state, const char *why) {
    lay_world();
    lay_content(is_there);
    game_world.hour = 100;
    play_hour();
    Recorder r(dll, folder);
    Recorder::Lies lies;
    lies.content = expected;
    check(r.attach(lies) && r.reads(), "ready");
    play_settled(r, 10);
    check(!r.has_stopped(), "the recording goes on: %s", r.file(L"bin\\collector.error.txt").c_str());
    check(r.leave(), "called off, done and gone");
    check_left(r, nullptr);
    check_last_status(r, 0);
    note_all();
    check(in_status(r.status(), "hours") == 10, "its hours are recorded, and the one at which the game stood: %llu", in_status(r.status(), "hours"));
    std::string told = r.file(L"content.json");
    size_t at = told.find("\"verification\"");
    std::string verdict = at == std::string::npos ? told : told.substr(at);
    check(has(verdict, (std::string("\"state\":\"") + state + "\"").c_str()) && has(verdict, why), "its content is %s: %s", state, verdict.c_str());
}
#define LISTS(notes, mounts, layers) "\"content_order_notes\":[" notes "],\"expected_mounts\":[" mounts "],\"mount_layers\":[" layers "],\"mod_descriptors\":[\"a.mod\"]"
#define A_MOD "{\"mod\":\"2819901234\"}"
#define A_DLC "{\"dlc\":\"dlc001\"}"
static const char NO_DLC[] = LISTS("", "\"M:/mods/a\",\"M:/game\"", A_MOD ",null");
static const char ORDER[] = LISTS("", "\"M:/game/dlc/dlc001\",\"M:/mods/a\",\"M:/game\"", A_DLC "," A_MOD ",null");
static const char TOLD[] = LISTS("{\"text\":\"the settings on the disk are others\"}", "\"M:/mods/a\",\"M:/game/dlc/dlc001\",\"M:/game\"", A_MOD "," A_DLC ",null");

const std::vector<Scenario> written_scenarios = {{L"whole-content", [] { content(nullptr, true, "verified", ""); }}, {L"whole-content-told", [] { content(TOLD, true, "partial", "the settings on the disk are others"); }}, {L"whole-content-other", [] { content(NO_DLC, true, "unverified", "mount 2, highest priority first, was not expected"); }}, {L"whole-content-order", [] { content(ORDER, true, "partial", "was mounted in another order"); }}, {L"whole-content-gone", [] { content(nullptr, false, "unverified", "DLC map unavailable"); }}, {L"whole-roster-trap", [] { roster(true); }}, {L"whole-roster-slow", [] { roster(false); }}, {L"written-queue", [] { poisoned(AT_QUEUE); }}, {L"written-said", [] { poisoned(AT_SAID); }}, {L"written-writer", [] { poisoned(AT_WRITER); }}, {L"written", written}, {L"written-late", late}, {L"written-doubt", doubt}, {L"written-trap", commands_trap}, {L"written-disk", disk}, {L"written-unread", unread_hours}, {L"written-again", again}, {L"written-cut", gone_on_without}, {L"whole", [] { lay_world(); written(); }}, {L"whole-late", [] { lay_world(); late(); }}, {L"whole-pressure", [] { lay_world(); one_unread(true); }}, {L"whole-doubt", [] { doubt(true, false); }}, {L"whole-doubt-disk", [] { doubt(true, true); }}, {L"whole-unread", [] { lay_world(); one_unread(); }}, {L"whole-world", [] { lay_world(); world_unread(); }}, {L"whole-refused", [] { lay_world(); some_refused(); }}, {L"whole-cut", [] { lay_world(); cut_in_each_job(); }}, {L"whole-trap", [] { lay_world(); trap_in_jobs(AT_PART, {1, 7, 14}); }}, {L"whole-trap-told", [] { lay_world(); trap_in_jobs(AT_JOB, {1, 5, 10}); }}, {L"whole-trap-errand", [] { lay_world(); trap_when_whole(AT_ERRAND); }}, {L"whole-trap-daily", [] { lay_world(); trap_when_whole(AT_DAILY); }},
    {L"whole-allocation", [] { lay_world(); one_allocation(); }},
    {L"whole-errand-again", [] { lay_world(); trap_in_each_hour(AT_ERRAND); }}, {L"whole-daily-again", [] { lay_world(); trap_in_each_hour(AT_DAILY); }}, {L"whole-trap-inner", [] { lay_world(); trap_in_each_errand(); }}};
